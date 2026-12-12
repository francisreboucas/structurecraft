//! Assembly of the truss equations and the path-following solver (TrussPy `Model.equilibrium`,
//! `Model.stiffness`, `solvers.pathfollow`, `solvers.newton` and `dxmax_control`).
//!
//! The unknowns are `x = [U_red, λ]`: the active displacements followed by the load
//! proportionality factor. The extended system of an increment is
//!
//! ```text
//! f(x) = | r(U) − f_const − λ f_step |  (equilibrium of the active DOF)
//!        | x[j] − x_max               |  (control equation)
//!
//! J(x) = | K_T   −f_step |
//!        | e_jᵀ          |
//! ```

use crate::linalg::{Matrix, norm};
use crate::material::{Material, sign};
use crate::model::{Model, ModelError};
use crate::results::{Diagnostics, ElementResult, Increment, Solution, StepSummary, Termination};

struct Elem {
    label: i64,
    nodes: [usize; 2],
    area: f64,
    material: Material,
    /// Undeformed axis `X_E − X_A`.
    dx0: [f64; 3],
    /// Undeformed length.
    length: f64,
}

/// The model in solver form: nodes sorted by label, degrees of freedom numbered
/// `3 · node_index + component`.
pub(crate) struct System {
    labels: Vec<i64>,
    elems: Vec<Elem>,
    ndof: usize,
    /// Active (free) degrees of freedom, ascending.
    active: Vec<usize>,
    /// Degree of freedom → index among the active ones.
    reduced: Vec<Option<usize>>,
    /// Reference forces per step, full DOF vectors.
    forces: Vec<Vec<f64>>,
}

/// What an evaluation of all elements gives.
struct Assembly {
    /// Internal forces, full DOF vector.
    r: Vec<f64>,
    /// `(stretch, stress, force, trial state)` per element.
    elems: Vec<(f64, f64, f64, [f64; 2])>,
}

/// Extended residual (and Jacobian) at one `x`.
struct Extended {
    f: Vec<f64>,
    jac: Matrix,
}

/// Load and control data of the current cycle.
struct Ctx<'a> {
    f_const: &'a [f64],
    f_step: &'a [f64],
    j: i64,
    xmax: f64,
}

struct NewtonOut {
    x: Vec<f64>,
    success: bool,
    iterations: usize,
    f_norm: f64,
}

/// Index of the signed, 1-based component `j` in a vector of length `len` (0 is the last
/// component, like Python's index −1).
fn idx(j: i64, len: usize) -> usize {
    if j == 0 {
        len - 1
    } else {
        (j.unsigned_abs() - 1) as usize
    }
}

fn sgn(j: i64) -> f64 {
    sign(j as f64)
}

/// Component with the largest `|dx / dxmax|` (1-based; on ties the last one) and its signed
/// ratio.
fn max_ratio(dx: &[f64], dxmax: &[f64]) -> (i64, f64) {
    let mut best = (0usize, -1.0_f64, 0.0_f64);
    for (i, (d, m)) in dx.iter().zip(dxmax).enumerate() {
        let r = d / m;
        if r.abs() >= best.1 {
            best = (i, r.abs(), r);
        }
    }
    (best.0 as i64 + 1, best.2)
}

impl System {
    pub fn build(model: &Model) -> Result<Self, ModelError> {
        let labels = model.validate()?;
        let index = |l: i64| labels.binary_search(&l).expect("validated node");
        let coords: Vec<[f64; 3]> = {
            let mut c = vec![[0.0; 3]; labels.len()];
            for n in &model.nodes {
                c[index(n.label)] = n.coord;
            }
            c
        };
        let elems = model
            .elements
            .iter()
            .map(|e| {
                let nodes = [index(e.conn[0]), index(e.conn[1])];
                let dx0 = std::array::from_fn(|i| coords[nodes[1]][i] - coords[nodes[0]][i]);
                Elem {
                    label: e.label,
                    nodes,
                    area: e.area,
                    material: e.material,
                    length: norm(&dx0),
                    dx0,
                }
            })
            .collect();

        let ndof = 3 * labels.len();
        let mut free = vec![true; ndof];
        for b in &model.boundaries {
            let n = index(b.node);
            for c in 0..3 {
                free[3 * n + c] = b.free[c];
            }
        }
        let active: Vec<usize> = (0..ndof).filter(|d| free[*d]).collect();
        if active.is_empty() {
            return Err(ModelError::NoActiveDof);
        }
        let mut reduced = vec![None; ndof];
        for (k, d) in active.iter().enumerate() {
            reduced[*d] = Some(k);
        }

        let nsteps = model.nsteps();
        let mut forces = vec![vec![0.0; ndof]; nsteps];
        for f in &model.forces {
            let n = index(f.node);
            for (s, v) in f.steps.iter().enumerate() {
                forces[s][3 * n..3 * n + 3].copy_from_slice(v);
            }
        }

        let nx = active.len() as i64 + 1;
        let s = &model.settings;
        if s.j_fixed && s.j0.is_some_and(|j| j.abs() > nx) {
            return Err(ModelError::InvalidSettings(format!(
                "`j0` must lie in ±1…{nx} (active DOF + LPF)"
            )));
        }
        for step in 0..nsteps {
            if let Some(Some(xl)) = s.xlimit.get(step)
                && !(0..=nx).contains(&xl.component)
            {
                return Err(ModelError::InvalidSettings(format!(
                    "`xlimit` component must lie in 0…{nx} (0 = LPF)"
                )));
            }
        }

        Ok(Self {
            labels,
            elems,
            ndof,
            active,
            reduced,
            forces,
        })
    }

    fn n1(&self) -> usize {
        self.active.len()
    }

    /// Full displacement vector from the unknowns.
    fn full_u(&self, x: &[f64]) -> Vec<f64> {
        let mut u = vec![0.0; self.ndof];
        for (k, d) in self.active.iter().enumerate() {
            u[*d] = x[k];
        }
        u
    }

    /// Internal forces and element results at displacements `u`; with `k`, also adds the
    /// tangent stiffness of the active DOF into its top-left block (TrussPy `truss`).
    fn assemble(&self, u: &[f64], state: &[[f64; 2]], mut k: Option<&mut Matrix>) -> Assembly {
        let mut r = vec![0.0; self.ndof];
        let mut out = Vec::with_capacity(self.elems.len());
        for (e, st) in self.elems.iter().zip(state) {
            let [a, b] = e.nodes;
            let dx: [f64; 3] = std::array::from_fn(|i| e.dx0[i] + u[3 * b + i] - u[3 * a + i]);
            let l = norm(&dx);
            let n: [f64; 3] = std::array::from_fn(|i| dx[i] / l);
            let stretch = l / e.length;
            let upd = e.material.update(stretch - 1.0, *st);
            let force = upd.stress * e.area;
            for i in 0..3 {
                r[3 * a + i] -= force * n[i];
                r[3 * b + i] += force * n[i];
            }
            if let Some(k) = k.as_deref_mut() {
                let ka = upd.tangent * e.area / e.length;
                let kg = force / l;
                for i in 0..3 {
                    for j in 0..3 {
                        let eye = if i == j { 1.0 } else { 0.0 };
                        let v = ka * n[i] * n[j] + kg * (eye - n[i] * n[j]);
                        for (p, q, s) in [(a, a, 1.0), (a, b, -1.0), (b, a, -1.0), (b, b, 1.0)] {
                            if let (Some(ri), Some(cj)) =
                                (self.reduced[3 * p + i], self.reduced[3 * q + j])
                            {
                                k.add(ri, cj, s * v);
                            }
                        }
                    }
                }
            }
            out.push((stretch, upd.stress, force, upd.state));
        }
        Assembly { r, elems: out }
    }

    fn extended(&self, x: &[f64], ctx: &Ctx, state: &[[f64; 2]]) -> Extended {
        let n1 = self.n1();
        let mut jac = Matrix::zeros(n1 + 1);
        let asm = self.assemble(&self.full_u(x), state, Some(&mut jac));
        let lpf = x[n1];
        let mut f = Vec::with_capacity(n1 + 1);
        for (k, d) in self.active.iter().enumerate() {
            f.push(asm.r[*d] - ctx.f_const[*d] - lpf * ctx.f_step[*d]);
            jac.set(k, n1, -ctx.f_step[*d]);
        }
        let jj = idx(ctx.j, n1 + 1);
        f.push(x[jj] - ctx.xmax);
        jac.set(n1, jj, 1.0);
        Extended { f, jac }
    }

    /// Newton-Raphson on the extended system (TrussPy `newton`).
    fn newton(
        &self,
        x: &[f64],
        nfev: usize,
        tol: (f64, f64),
        ctx: &Ctx,
        state: &[[f64; 2]],
    ) -> NewtonOut {
        let mut x = x.to_vec();
        let mut cur = self.extended(&x, ctx, state);
        let mut out = NewtonOut {
            x: Vec::new(),
            success: false,
            iterations: 0,
            f_norm: f64::INFINITY,
        };
        for n in 0..nfev {
            out.iterations = n + 1;
            let rhs: Vec<f64> = cur.f.iter().map(|v| -v).collect();
            let Some(dx) = cur.jac.solve(&rhs) else {
                break;
            };
            for (xi, di) in x.iter_mut().zip(&dx) {
                *xi += di;
            }
            cur = self.extended(&x, ctx, state);
            out.f_norm = norm(&cur.f);
            if out.f_norm < tol.0 && norm(&dx) < tol.1 {
                out.success = true;
                break;
            }
        }
        out.x = x;
        out
    }

    fn increment(
        &self,
        step: usize,
        x: &[f64],
        f_const: &[f64],
        f_step: &[f64],
        asm: &Assembly,
        states: &[[f64; 2]],
    ) -> Increment {
        let n1 = self.n1();
        let u = self.full_u(x);
        let lpf = x[n1];
        let per_node = |v: &dyn Fn(usize) -> f64| -> Vec<[f64; 3]> {
            (0..self.labels.len())
                .map(|n| std::array::from_fn(|c| v(3 * n + c)))
                .collect()
        };
        Increment {
            step,
            lpf,
            converged: true,
            displacements: per_node(&|d| u[d]),
            internal_forces: per_node(&|d| asm.r[d]),
            external_forces: per_node(&|d| f_const[d] + lpf * f_step[d]),
            elements: self
                .elems
                .iter()
                .zip(&asm.elems)
                .zip(states)
                .map(|((e, r), st)| ElementResult {
                    label: e.label,
                    stretch: r.0,
                    stress: r.1,
                    force: r.2,
                    state: *st,
                })
                .collect(),
            diagnostics: None,
        }
    }
}

/// Step-width adaptation (TrussPy `dxmax_control`). Returns whether `dxmax` changed.
#[allow(clippy::too_many_arguments)]
fn dxmax_control(
    dxmax: &mut [f64],
    dxmax0: &[f64],
    j: i64,
    j0: i64,
    z: &mut usize,
    b: &mut i64,
    success: bool,
    n: usize,
    nfev: usize,
    s: &crate::model::Settings,
) -> bool {
    let mut changed = false;
    if !success {
        if dxmax[0] > dxmax0[0] * s.minfac {
            let final_reduction = *z + 1 == s.cycl;
            if final_reduction {
                *z = 0;
            }
            if j0 == j || final_reduction {
                dxmax.iter_mut().for_each(|v| *v /= s.reduce);
                changed = true;
                *b = 0;
            }
        }
    } else if dxmax[0] < dxmax0[0] * s.maxfac {
        if j0 == j && *z == 0 && *b > 3 {
            let factor = 1.0 + (nfev as f64 - n as f64) / nfev as f64 * s.increase;
            dxmax.iter_mut().for_each(|v| *v *= factor);
            changed = true;
        }
    } else if j == j0 {
        for (v, v0) in dxmax.iter_mut().zip(dxmax0) {
            *v = v0 * s.maxfac;
        }
        changed = true;
    }
    changed
}

/// Runs all load steps (TrussPy `Model.run`).
pub(crate) fn run(sys: &System, model: &Model) -> Solution {
    let s = &model.settings;
    let n1 = sys.n1();
    let nx = n1 + 1;
    let tol = (10f64.powf(-s.ftol), 10f64.powf(-s.xtol));
    let zero = vec![0.0; sys.ndof];

    let mut committed = vec![[0.0; 2]; sys.elems.len()];
    let mut x = vec![0.0; nx];
    let initial = {
        let asm = sys.assemble(&zero, &committed, None);
        sys.increment(0, &x, &zero, &zero, &asm, &committed)
    };
    let mut increments = vec![initial];
    let mut steps = Vec::new();
    let mut f_const = zero.clone();

    for (step, f_step) in sys.forces.iter().enumerate() {
        if let Some(prev) = steps.last().map(|p: &StepSummary| p.lpf_end) {
            for (c, f) in f_const.iter_mut().zip(&sys.forces[step - 1]) {
                *c += prev * f;
            }
        }
        let incs = s.incs.get(step).expect("validated");
        let xlimit = s.xlimit.get(step).expect("validated");

        // reset the LPF, keep the displacements
        x[n1] = 0.0;
        let mut dxmax = vec![s.du; nx];
        dxmax[n1] = s.dlpf;
        let dxmax0 = dxmax.clone();
        let mut j: i64 = if s.j_fixed {
            s.j0.expect("validated")
        } else {
            nx as i64
        };
        let mut b: i64 = 4;
        let mut termination = Termination::IncrementsExhausted;
        let mut count = 0;

        for _ in 0..incs {
            let x0 = x.clone();
            let mut z = 0usize;
            let mut cycles = 0usize;
            let mut n_pre = 0usize;
            let mut guess: Option<Vec<f64>> = None;
            let mut stop = None;
            let mut converged = false;
            let mut diag = None;

            // predict the control component with one linearized iteration
            if s.j_pre && !s.j_fixed {
                let jj = idx(j, nx);
                let ctx = Ctx {
                    f_const: &f_const,
                    f_step,
                    j,
                    xmax: x[jj] + dxmax[jj] * sgn(j),
                };
                let pre = sys.newton(&x, 1, tol, &ctx, &committed);
                n_pre = pre.iterations;
                let dx: Vec<f64> = pre.x.iter().zip(&x0).map(|(a, b)| a - b).collect();
                let (i1, v1) = max_ratio(&dx, &dxmax);
                if v1 != 0.0 {
                    j = i1 * sign(v1) as i64;
                    guess = Some(x0.iter().zip(&dx).map(|(a, d)| a + d / v1.abs()).collect());
                    if pre.success && v1.abs() <= s.dxtol {
                        // the linearized step is already the solution
                        x = pre.x;
                        converged = true;
                        diag = Some(Diagnostics {
                            cycles: 1,
                            iterations: n_pre,
                            control: j,
                            residual_norm: pre.f_norm,
                            du: dxmax[0],
                            dlpf: dxmax[n1],
                        });
                    }
                }
            }

            while !converged {
                cycles += 1;
                let j0 = j;
                let jj = idx(j, nx);
                let ctx = Ctx {
                    f_const: &f_const,
                    f_step,
                    j,
                    xmax: x0[jj] + dxmax[jj] * sgn(j),
                };
                let start = match (&guess, z) {
                    (Some(g), 0) => g.clone(),
                    _ => x0.clone(),
                };
                let nfev = s.nfev - n_pre;
                let out = sys.newton(&start, nfev, tol, &ctx, &committed);
                x = out.x;

                let dx: Vec<f64> = x.iter().zip(&x0).map(|(a, b)| a - b).collect();
                let (i1, v1) = max_ratio(&dx, &dxmax);
                if !s.j_fixed {
                    j = i1 * sign(v1) as i64;
                }
                diag = Some(Diagnostics {
                    cycles,
                    iterations: out.iterations + n_pre,
                    control: j0,
                    residual_norm: out.f_norm,
                    du: dxmax[0],
                    dlpf: dxmax[n1],
                });

                let valid = if s.j_fixed {
                    let k = idx(j, nx);
                    (dx[k] / dxmax[k]).abs() <= s.dxtol
                } else {
                    dx.iter().zip(&dxmax).all(|(d, m)| (d / m).abs() <= s.dxtol)
                };

                let sc_changed = s.stepcontrol
                    && dxmax_control(
                        &mut dxmax,
                        &dxmax0,
                        j,
                        j0,
                        &mut z,
                        &mut b,
                        out.success,
                        out.iterations,
                        nfev,
                        s,
                    );

                if valid && out.success {
                    b += 1;
                    converged = true;
                    break;
                }
                if z + 1 == s.cycl {
                    stop = Some(Termination::RecyclesExhausted);
                    break;
                }
                if j0 == j && !out.success && !sc_changed {
                    stop = Some(Termination::NotConverged);
                    break;
                }
                if !out.success {
                    j = j0;
                }
                z += 1;
                n_pre = 0;
            }

            // results at x; a converged increment commits the material state
            let asm = sys.assemble(&sys.full_u(&x), &committed, None);
            if converged {
                for (c, e) in committed.iter_mut().zip(&asm.elems) {
                    *c = e.3;
                }
            }
            let mut inc = sys.increment(step + 1, &x, &f_const, f_step, &asm, &committed);
            inc.converged = converged;
            inc.diagnostics = diag;
            increments.push(inc);
            count += 1;

            if let Some(t) = stop {
                termination = t;
                break;
            }
            if let Some(xl) = xlimit
                && x[idx(xl.component, nx)].abs() > xl.max
            {
                termination = Termination::LimitReached;
                break;
            }
        }

        steps.push(StepSummary {
            step: step + 1,
            increments: count,
            lpf_end: if count > 0 { x[n1] } else { 0.0 },
            termination,
        });
    }

    Solution {
        node_labels: sys.labels.clone(),
        active_dofs: sys
            .active
            .iter()
            .map(|d| (sys.labels[d / 3], d % 3))
            .collect(),
        increments,
        steps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_index_follows_python() {
        assert_eq!(idx(3, 5), 2);
        assert_eq!(idx(-3, 5), 2);
        assert_eq!(idx(0, 5), 4);
    }

    #[test]
    fn max_ratio_prefers_last_on_ties() {
        assert_eq!(max_ratio(&[0.1, -0.2, 0.2], &[1.0, 1.0, 1.0]), (3, 0.2));
        assert_eq!(max_ratio(&[0.1, -0.4, 0.2], &[1.0, 1.0, 1.0]), (2, -0.4));
    }
}
