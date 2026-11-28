//! Code-neutral strain-compatibility analysis of rectangular sections with symmetric bars, shared
//! by the design codes. Each code supplies its rectangular stress block and steel design stress.

/// Rectangular stress block: uniform `stress` over `depth_factor · x`, crushing strain `eps_cu`.
#[derive(Debug, Clone, Copy)]
pub struct Block {
    pub stress: f64,
    pub depth_factor: f64,
    pub eps_cu: f64,
}

/// Elastic-perfectly plastic reinforcement: design yield stress `fy` and modulus `es`.
#[derive(Debug, Clone, Copy)]
pub struct Steel {
    pub fy: f64,
    pub es: f64,
}

/// Squash load: the whole section at the block stress and the bars at the stress reached at a
/// uniform 2 ‰ shortening (at most `fy`).
pub fn n_max(b: f64, h: f64, as_total: f64, block: Block, steel: Steel) -> f64 {
    block.stress * b * h + as_total * steel.fy.min(0.002 * steel.es)
}

/// Resisting moment of a rectangle (width `b`, depth `h` in the bending plane) with `as_face`
/// on each face at `d'`, under axial force `n` (compression positive), found by bisection on the
/// neutral axis depth. `None` when `n` reaches the squash load.
pub fn m_resist(
    b: f64,
    h: f64,
    as_face: f64,
    d_prime: f64,
    block: Block,
    steel: Steel,
    n: f64,
) -> Option<f64> {
    let sigma = |y: f64, x: f64| (block.eps_cu * (x - y) / x * steel.es).clamp(-steel.fy, steel.fy);
    let forces = |x: f64| {
        let a = (block.depth_factor * x).min(h);
        let fc = block.stress * b * a;
        let (s1, s2) = (sigma(d_prime, x), sigma(h - d_prime, x));
        let n = fc + as_face * (s1 + s2);
        let m = fc * (h / 2.0 - a / 2.0) + as_face * (s1 - s2) * (h / 2.0 - d_prime);
        (n, m)
    };
    if n >= n_max(b, h, 2.0 * as_face, block, steel) {
        return None;
    }
    let (mut lo, mut hi) = (1e-6, 50.0 * h);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if forces(mid).0 < n {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(forces(0.5 * (lo + hi)).1.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no axial force and tension bars only effectively yielding, the moment is close to
    /// the steel couple; at the squash load there is no capacity left.
    #[test]
    fn interaction_end_points() {
        let block = Block {
            stress: 20e6,
            depth_factor: 0.8,
            eps_cu: 0.0035,
        };
        let steel = Steel {
            fy: 435e6,
            es: 200e9,
        };
        let (b, h, d, a) = (0.3, 0.5, 0.05, 1000e-6);
        let m0 = m_resist(b, h, a, d, block, steel, 0.0).unwrap();
        assert!(m0 > 0.9 * a * 435e6 * (h - 2.0 * d) && m0 < 1.2 * a * 435e6 * (h - d));
        assert!(m_resist(b, h, a, d, block, steel, 500e3).unwrap() > m0);
        assert!(m_resist(b, h, a, d, block, steel, n_max(b, h, 2.0 * a, block, steel)).is_none());
    }
}
