//! Sparse symmetric matrices: assembly, minimum-degree ordering and a supernodal LDLᵀ
//! factorization, shared by the frame solver and the analyses built on it (second order,
//! modal).

// Matrix code indexes several arrays with the same counters; ranges read clearer here.
#![allow(clippy::needless_range_loop)]

use std::collections::BTreeSet;

/// Symmetric sparse matrix being assembled: the entries of its upper triangle, by column.
pub(crate) struct Sparse {
    pub(crate) cols: Vec<Vec<(usize, f64)>>,
}

impl Sparse {
    pub(crate) fn new(n: usize) -> Self {
        Self {
            cols: vec![vec![]; n],
        }
    }

    pub(crate) fn add(&mut self, i: usize, j: usize, v: f64) {
        let (i, j) = if i <= j { (i, j) } else { (j, i) };
        self.cols[j].push((i, v));
    }

    /// Each column sorted by row, the entries of one position summed (in the order they were
    /// added, so the same model always gives the same matrix).
    pub(crate) fn compress(mut self) -> Self {
        for col in &mut self.cols {
            col.sort_by_key(|e| e.0);
            let mut out: Vec<(usize, f64)> = Vec::with_capacity(col.len());
            for &(i, v) in col.iter() {
                match out.last_mut() {
                    Some(last) if last.0 == i => last.1 += v,
                    _ => out.push((i, v)),
                }
            }
            *col = out;
        }
        self
    }

    pub(crate) fn diagonal(&self, j: usize) -> f64 {
        self.cols[j].iter().filter(|e| e.0 == j).map(|e| e.1).sum()
    }
}

/// Sparse LDLᵀ factors, supernodal: columns of L with the same structure below the diagonal
/// (the six equations of a joint, and the chains minimum degree eliminates together) form a
/// supernode whose entries are one dense column-major block, so the work runs over contiguous
/// memory instead of one entry at a time. The diagonal of L (ones) is stored in the blocks; D
/// apart.
pub(crate) struct Ldl {
    /// First column of each supernode, and `n` at the end.
    first: Vec<usize>,
    /// Where the rows of each supernode start in `rows` (its own columns come first).
    row_start: Vec<usize>,
    rows: Vec<usize>,
    /// Where the block of each supernode starts in `values` (`rows × columns`, by column).
    value_start: Vec<usize>,
    values: Vec<f64>,
    d: Vec<f64>,
}

const NONE: usize = usize::MAX;

/// Elimination tree of a compressed matrix and the number of entries below the diagonal of
/// each column of L (row subtrees: row k of L is the part of the tree its entries of A reach).
fn etree(a: &Sparse) -> (Vec<usize>, Vec<usize>) {
    let n = a.cols.len();
    let mut parent = vec![NONE; n];
    let mut flag = vec![NONE; n];
    let mut count = vec![0usize; n];
    for k in 0..n {
        flag[k] = k;
        for &(row, _) in &a.cols[k] {
            let mut i = row;
            while flag[i] != k {
                if parent[i] == NONE {
                    parent[i] = k;
                }
                count[i] += 1;
                flag[i] = k;
                i = parent[i];
            }
        }
    }
    (parent, count)
}

/// Multiply-adds of the factorization of `a` in its order (Σ of the squared column counts of
/// L), from the symbolic analysis alone.
pub(crate) fn factor_cost(a: &Sparse) -> f64 {
    etree(a).1.iter().map(|&c| (c as f64) * (c as f64)).sum()
}

impl Ldl {
    /// Factors a compressed matrix in its own order (left-looking supernodal LDLᵀ, after Ng and
    /// Peyton: each supernode gathers its columns of A, takes the updates of the supernodes
    /// below it in the elimination tree that reach its columns, then factors its dense block).
    /// Also returns the equations with a zero pivot, which the caller restrains (`penalty`
    /// replaces their pivot).
    pub(crate) fn factor(a: &Sparse, penalty: f64) -> (Self, Vec<usize>) {
        let n = a.cols.len();
        // the lower triangle by column (A is kept as its upper triangle by column)
        let mut lower: Vec<Vec<(usize, f64)>> = vec![vec![]; n];
        for (j, col) in a.cols.iter().enumerate() {
            for &(i, v) in col {
                lower[i].push((j, v));
            }
        }

        // ---- symbolic
        let (parent, count) = etree(a);
        let mut children = vec![0usize; n];
        for &p in &parent {
            if p != NONE {
                children[p] += 1;
            }
        }
        // fundamental supernodes: j joins j − 1 when it is j − 1's parent, its only child, and
        // has the same structure below
        let mut first = vec![0];
        for j in 1..n {
            let joins = parent[j - 1] == j && children[j] == 1 && count[j - 1] == count[j] + 1;
            if !joins {
                first.push(j);
            }
        }
        if n == 0 {
            first.clear();
        }
        first.push(n);
        let ns = first.len() - 1;
        let mut snode = vec![0usize; n];
        for s in 0..ns {
            snode[first[s]..first[s + 1]].fill(s);
        }
        // supernodes whose parent (in the tree of supernodes) is s
        let mut kids: Vec<Vec<usize>> = vec![vec![]; ns];
        for s in 0..ns {
            let p = parent[first[s + 1] - 1];
            if p != NONE {
                kids[snode[p]].push(s);
            }
        }
        // rows of each supernode: its columns, the rows of A below them and the rows of its
        // children below them
        let mut row_start = Vec::with_capacity(ns + 1);
        let mut rows: Vec<usize> = Vec::new();
        let mut mark = vec![NONE; n];
        for s in 0..ns {
            let (f, end) = (first[s], first[s + 1]);
            row_start.push(rows.len());
            rows.extend(f..end);
            let below = rows.len();
            for c in f..end {
                for &(r, _) in &lower[c] {
                    if r >= end && mark[r] != s {
                        mark[r] = s;
                        rows.push(r);
                    }
                }
            }
            for &k in &kids[s] {
                for p in row_start[k]..row_start[k + 1] {
                    let r = rows[p];
                    if r >= end && mark[r] != s {
                        mark[r] = s;
                        rows.push(r);
                    }
                }
            }
            rows[below..].sort_unstable();
            debug_assert_eq!(rows.len() - row_start[s], count[f] + 1);
        }
        row_start.push(rows.len());
        let mut value_start = Vec::with_capacity(ns + 1);
        let mut at = 0;
        for s in 0..ns {
            value_start.push(at);
            at += (row_start[s + 1] - row_start[s]) * (first[s + 1] - first[s]);
        }
        value_start.push(at);

        // ---- numeric
        let mut values = vec![0.0; at];
        let mut d = vec![0.0; n];
        let mut weak = vec![];
        let mut map = vec![0usize; n];
        let mut a_diag = vec![0.0; n];
        // supernodes waiting to update supernode s (a list through `next`), and the row of
        // each where its next update starts
        let mut head = vec![NONE; ns];
        let mut next = vec![NONE; ns];
        let mut pos = vec![0usize; ns];
        let mut work: Vec<f64> = Vec::new();
        for s in 0..ns {
            let (f, end) = (first[s], first[s + 1]);
            let w = end - f;
            let srows = &rows[row_start[s]..row_start[s + 1]];
            let nr = srows.len();
            for (p, &r) in srows.iter().enumerate() {
                map[r] = p;
            }
            let base = value_start[s];
            let (done, block) = values.split_at_mut(base);
            let block = &mut block[..nr * w];
            for c in f..end {
                for &(r, v) in &lower[c] {
                    block[(c - f) * nr + map[r]] += v;
                    if r == c {
                        a_diag[c] += v;
                    }
                }
            }

            // updates of the supernodes below
            let mut k = std::mem::replace(&mut head[s], NONE);
            while k != NONE {
                let k_next = next[k];
                let kf = first[k];
                let kw = first[k + 1] - kf;
                let krows = &rows[row_start[k]..row_start[k + 1]];
                let knr = krows.len();
                let p1 = pos[k];
                let mut p2 = p1;
                while p2 < knr && krows[p2] < end {
                    p2 += 1;
                }
                let (m, c) = (knr - p1, p2 - p1);
                // W = L_K[p1.., :] · D_K · L_K[p1..p2, :]ᵀ, lower part, by column
                work.clear();
                work.resize(m * c, 0.0);
                let kval = &done[value_start[k]..value_start[k] + knr * kw];
                for t in 0..kw {
                    let col = &kval[t * knr + p1..(t + 1) * knr];
                    let dt = d[kf + t];
                    for jj in 0..c {
                        let x = col[jj] * dt;
                        if x != 0.0 {
                            let wcol = &mut work[jj * m..(jj + 1) * m];
                            for (wi, li) in wcol[jj..].iter_mut().zip(&col[jj..]) {
                                *wi += li * x;
                            }
                        }
                    }
                }
                for jj in 0..c {
                    let dst = (krows[p1 + jj] - f) * nr;
                    for ii in jj..m {
                        block[dst + map[krows[p1 + ii]]] -= work[jj * m + ii];
                    }
                }
                pos[k] = p2;
                if p2 < knr {
                    let t = snode[krows[p2]];
                    next[k] = head[t];
                    head[t] = k;
                }
                k = k_next;
            }

            // dense LDLᵀ of the block (its diagonal part and the rows below)
            for c in 0..w {
                let col = f + c;
                let mut dk = block[c * nr + c];
                if dk.abs() <= 1e-9 * a_diag[col].abs().max(1.0) {
                    weak.push(col);
                    dk = penalty;
                }
                d[col] = dk;
                let (left, right) = block.split_at_mut((c + 1) * nr);
                let lc = &mut left[c * nr..];
                lc[c] = 1.0;
                for v in &mut lc[c + 1..] {
                    *v /= dk;
                }
                for c2 in c + 1..w {
                    let x = lc[c2] * dk;
                    if x != 0.0 {
                        let dst = &mut right[(c2 - c - 1) * nr..(c2 - c) * nr];
                        for (t, l) in dst[c2..].iter_mut().zip(&lc[c2..]) {
                            *t -= l * x;
                        }
                    }
                }
            }
            if w < nr {
                pos[s] = w;
                let t = snode[srows[w]];
                next[s] = head[t];
                head[t] = s;
            }
        }
        (
            Self {
                first,
                row_start,
                rows,
                value_start,
                values,
                d,
            },
            weak,
        )
    }

    /// Number of stored entries of L (including the diagonal blocks).
    #[cfg(test)]
    pub(crate) fn stored(&self) -> usize {
        self.values.len()
    }

    /// Solves `A x = b` in place.
    pub(crate) fn solve(&self, b: &mut [f64]) {
        let ns = self.first.len() - 1;
        for s in 0..ns {
            let (f, w, rows, block) = self.block(s);
            let nr = rows.len();
            for c in 0..w {
                let x = b[f + c];
                if x != 0.0 {
                    let col = &block[c * nr..(c + 1) * nr];
                    for (&r, &l) in rows[c + 1..].iter().zip(&col[c + 1..]) {
                        b[r] -= l * x;
                    }
                }
            }
        }
        for (x, d) in b.iter_mut().zip(&self.d) {
            *x /= d;
        }
        for s in (0..ns).rev() {
            let (f, w, rows, block) = self.block(s);
            let nr = rows.len();
            for c in (0..w).rev() {
                let col = &block[c * nr..(c + 1) * nr];
                let mut x = b[f + c];
                for (&r, &l) in rows[c + 1..].iter().zip(&col[c + 1..]) {
                    x -= l * b[r];
                }
                b[f + c] = x;
            }
        }
    }

    fn block(&self, s: usize) -> (usize, usize, &[usize], &[f64]) {
        let f = self.first[s];
        (
            f,
            self.first[s + 1] - f,
            &self.rows[self.row_start[s]..self.row_start[s + 1]],
            &self.values[self.value_start[s]..self.value_start[s + 1]],
        )
    }
}

/// Symmetric matrix by rows, both triangles, for products.
pub(crate) struct Csr {
    start: Vec<usize>,
    cols: Vec<usize>,
    values: Vec<f64>,
}

impl Csr {
    pub(crate) fn from_upper(a: &Sparse) -> Self {
        let n = a.cols.len();
        let mut len = vec![0usize; n];
        for (j, col) in a.cols.iter().enumerate() {
            for &(i, _) in col {
                len[i] += 1;
                if i != j {
                    len[j] += 1;
                }
            }
        }
        let mut start = Vec::with_capacity(n + 1);
        let mut at = 0;
        for l in &len {
            start.push(at);
            at += l;
        }
        start.push(at);
        let mut fill = start.clone();
        let mut cols = vec![0; at];
        let mut values = vec![0.0; at];
        for (j, col) in a.cols.iter().enumerate() {
            for &(i, v) in col {
                cols[fill[i]] = j;
                values[fill[i]] = v;
                fill[i] += 1;
                if i != j {
                    cols[fill[j]] = i;
                    values[fill[j]] = v;
                    fill[j] += 1;
                }
            }
        }
        Self {
            start,
            cols,
            values,
        }
    }

    pub(crate) fn mul(&self, x: &[f64], y: &mut [f64]) {
        for (i, yi) in y.iter_mut().enumerate() {
            let r = self.start[i]..self.start[i + 1];
            *yi = self.cols[r.clone()]
                .iter()
                .zip(&self.values[r])
                .map(|(&j, &v)| v * x[j])
                .sum();
        }
    }
}

/// Conjugate gradients preconditioned by the inverse of the diagonal blocks of the matrix (the
/// equations of one joint), for systems whose direct factorization would cost too much: a
/// solve costs a few hundred products with the matrix instead of a fill that grows much
/// faster than the model (as femr does with a Jacobi preconditioner on large models).
pub(crate) struct Pcg {
    a: Csr,
    /// Equations of each block, and the inverse of its diagonal block (by row).
    blocks: Vec<(Vec<usize>, Vec<f64>)>,
    /// Relative residual at which a solve stops.
    tol: f64,
    max_iterations: usize,
}

/// Inverse of a small dense matrix (Gauss-Jordan with partial pivoting); `None` if singular.
fn invert(mut m: Vec<f64>, n: usize) -> Option<Vec<f64>> {
    let scale = m.iter().fold(0.0_f64, |a, v| a.max(v.abs()));
    let mut inv = vec![0.0; n * n];
    for i in 0..n {
        inv[i * n + i] = 1.0;
    }
    for c in 0..n {
        let p = (c..n).max_by(|&x, &y| m[x * n + c].abs().total_cmp(&m[y * n + c].abs()))?;
        if m[p * n + c].abs() <= 1e-12 * scale {
            return None;
        }
        for j in 0..n {
            m.swap(c * n + j, p * n + j);
            inv.swap(c * n + j, p * n + j);
        }
        let d = m[c * n + c];
        for j in 0..n {
            m[c * n + j] /= d;
            inv[c * n + j] /= d;
        }
        for r in 0..n {
            let f = m[r * n + c];
            if r != c && f != 0.0 {
                for j in 0..n {
                    m[r * n + j] -= f * m[c * n + j];
                    inv[r * n + j] -= f * inv[c * n + j];
                }
            }
        }
    }
    Some(inv)
}

impl Pcg {
    /// `blocks`: the first equation of each block, in order. Equations with nothing on the
    /// diagonal are returned: the caller restrains them (zero right-hand side), and the solve
    /// keeps them at zero.
    pub(crate) fn new(a: &Sparse, blocks: &[usize]) -> (Self, Vec<usize>) {
        let n = a.cols.len();
        let csr = Csr::from_upper(a);
        let weak: Vec<usize> = (0..n).filter(|&j| a.diagonal(j) == 0.0).collect();
        let mut is_weak = vec![false; n];
        for &w in &weak {
            is_weak[w] = true;
        }
        let mut out = Vec::with_capacity(blocks.len());
        for (b, &first) in blocks.iter().enumerate() {
            let end = blocks.get(b + 1).copied().unwrap_or(n);
            let eqs: Vec<usize> = (first..end).filter(|&e| !is_weak[e]).collect();
            if eqs.is_empty() {
                continue;
            }
            let m = eqs.len();
            let mut dense = vec![0.0; m * m];
            for (ii, &e) in eqs.iter().enumerate() {
                let r = csr.start[e]..csr.start[e + 1];
                for (&j, &v) in csr.cols[r.clone()].iter().zip(&csr.values[r]) {
                    if let Some(jj) = eqs.iter().position(|&x| x == j) {
                        dense[ii * m + jj] = v;
                    }
                }
            }
            let inv = invert(dense.clone(), m).unwrap_or_else(|| {
                // a singular block (e.g. rotations tied only to one another): its diagonal
                let mut d = vec![0.0; m * m];
                for i in 0..m {
                    d[i * m + i] = 1.0 / dense[i * m + i];
                }
                d
            });
            out.push((eqs, inv));
        }
        (
            Self {
                a: csr,
                blocks: out,
                tol: 1e-12,
                max_iterations: n.clamp(100, 5000),
            },
            weak,
        )
    }

    fn precondition(&self, r: &[f64], z: &mut [f64]) {
        z.fill(0.0);
        for (eqs, inv) in &self.blocks {
            let m = eqs.len();
            for (ii, &e) in eqs.iter().enumerate() {
                z[e] = (0..m).map(|jj| inv[ii * m + jj] * r[eqs[jj]]).sum();
            }
        }
    }

    /// Solves in place; `false` (with `b` unchanged) when it does not converge, e.g. on a
    /// mechanism.
    pub(crate) fn solve(&self, b: &mut [f64]) -> bool {
        let n = b.len();
        let b_norm = b.iter().map(|v| v * v).sum::<f64>().sqrt();
        if b_norm == 0.0 {
            return true;
        }
        let mut x = vec![0.0; n];
        let mut r = b.to_vec();
        let mut z = vec![0.0; n];
        self.precondition(&r, &mut z);
        let mut p = z.clone();
        let mut q = vec![0.0; n];
        let mut rz: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        for _ in 0..self.max_iterations {
            self.a.mul(&p, &mut q);
            let pq: f64 = p.iter().zip(&q).map(|(a, b)| a * b).sum();
            if pq.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || !pq.is_finite() {
                return false;
            }
            let alpha = rz / pq;
            for i in 0..n {
                x[i] += alpha * p[i];
                r[i] -= alpha * q[i];
            }
            let r_norm = r.iter().map(|v| v * v).sum::<f64>().sqrt();
            if r_norm <= self.tol * b_norm {
                b.copy_from_slice(&x);
                return true;
            }
            self.precondition(&r, &mut z);
            let rz_new: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
            let beta = rz_new / rz;
            rz = rz_new;
            for i in 0..n {
                p[i] = z[i] + beta * p[i];
            }
        }
        false
    }
}

/// Above this many multiply-adds of a direct factorization (a few seconds) the stiffness
/// equations are solved by preconditioned conjugate gradients.
pub(crate) const DIRECT_COST_LIMIT: f64 = 2e10;

/// The solver of a stiffness matrix: a direct supernodal LDLᵀ, or preconditioned conjugate
/// gradients when the factorization would be too costly, falling back to the direct one if
/// they do not converge (a mechanism, or a matrix too ill-conditioned for them).
pub(crate) enum Factor {
    Direct(Ldl),
    Iterative {
        pcg: Pcg,
        matrix: Sparse,
        penalty: f64,
        fallback: std::cell::OnceCell<(Ldl, Vec<usize>)>,
    },
}

impl Factor {
    /// Chooses the solver; returns it with the equations it restrained (zero pivots for the
    /// direct one, empty diagonals for the iterative one).
    pub(crate) fn new(a: Sparse, penalty: f64, blocks: &[usize]) -> (Self, Vec<usize>) {
        Self::with_limit(a, penalty, blocks, DIRECT_COST_LIMIT)
    }

    pub(crate) fn with_limit(
        a: Sparse,
        penalty: f64,
        blocks: &[usize],
        limit: f64,
    ) -> (Self, Vec<usize>) {
        if factor_cost(&a) <= limit {
            let (l, weak) = Ldl::factor(&a, penalty);
            return (Factor::Direct(l), weak);
        }
        let (pcg, weak) = Pcg::new(&a, blocks);
        (
            Factor::Iterative {
                pcg,
                matrix: a,
                penalty,
                fallback: std::cell::OnceCell::new(),
            },
            weak,
        )
    }

    /// Solves in place.
    pub(crate) fn solve(&self, b: &mut [f64]) {
        match self {
            Factor::Direct(l) => l.solve(b),
            Factor::Iterative {
                pcg,
                matrix,
                penalty,
                fallback,
            } => {
                if fallback.get().is_none() && pcg.solve(b) {
                    return;
                }
                let (l, weak) = fallback.get_or_init(|| Ldl::factor(matrix, *penalty));
                for w in weak {
                    b[*w] = 0.0;
                }
                l.solve(b);
            }
        }
    }

    /// The zero pivots found by a direct factorization made after the iterative solver failed.
    pub(crate) fn late_weak(&self) -> &[usize] {
        match self {
            Factor::Iterative { fallback, .. } => fallback.get().map_or(&[], |f| &f.1),
            Factor::Direct(_) => &[],
        }
    }

    /// Negative pivots of the direct factorization (the matrix is not positive definite);
    /// 0 for the iterative solver, which only takes positive definite matrices (it falls back
    /// to the direct one otherwise).
    pub(crate) fn negative_pivots(&self) -> usize {
        let l = match self {
            Factor::Direct(l) => l,
            Factor::Iterative { fallback, .. } => match fallback.get() {
                Some((l, _)) => l,
                None => return 0,
            },
        };
        l.d.iter().filter(|d| **d < 0.0).count()
    }

    #[cfg(test)]
    pub(crate) fn is_iterative(&self) -> bool {
        matches!(self, Factor::Iterative { .. })
    }
}

/// Minimum-degree ordering of the nodes: the position of each in the elimination, which keeps
/// the factors of the stiffness matrix sparse (the node that couples the fewest others goes
/// first, and its neighbours become coupled to one another). Ties go to the lower node, so
/// the order is the same on every run.
pub(crate) fn min_degree(n: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut adj = vec![vec![]; n];
    for &(a, b) in edges {
        if a != b {
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    for a in adj.iter_mut() {
        a.sort_unstable();
        a.dedup();
    }
    let mut queue: BTreeSet<(usize, usize)> = (0..n).map(|v| (adj[v].len(), v)).collect();
    let mut pos = vec![0; n];
    let mut merged = vec![];
    for step in 0..n {
        let (_, v) = queue.pop_first().expect("one entry per node left");
        pos[v] = step;
        let around = std::mem::take(&mut adj[v]);
        for &u in &around {
            queue.remove(&(adj[u].len(), u));
            // adj[u] ∪ around, without u and v (both lists are sorted)
            merged.clear();
            let (mut i, mut j) = (0, 0);
            let (own, other) = (&adj[u], &around);
            while i < own.len() || j < other.len() {
                let next = match (own.get(i), other.get(j)) {
                    (Some(&x), Some(&y)) if x == y => {
                        i += 1;
                        j += 1;
                        x
                    }
                    (Some(&x), Some(&y)) if x < y => {
                        i += 1;
                        x
                    }
                    (Some(&x), None) => {
                        i += 1;
                        x
                    }
                    (_, Some(&y)) => {
                        j += 1;
                        y
                    }
                    (None, None) => break,
                };
                if next != u && next != v {
                    merged.push(next);
                }
            }
            adj[u].clone_from(&merged);
            queue.insert((adj[u].len(), u));
        }
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_ldl_solves_a_small_system() {
        // [4 1 0; 1 3 1; 0 1 2] x = [1 2 3]
        let mut k = Sparse::new(3);
        for (i, j, v) in [
            (0, 0, 4.0),
            (0, 1, 1.0),
            (1, 1, 2.0),
            (1, 1, 1.0),
            (2, 1, 1.0),
            (2, 2, 2.0),
        ] {
            k.add(i, j, v);
        }
        let (k, weak) = Ldl::factor(&k.compress(), 1e12);
        assert!(weak.is_empty());
        let mut b = [1.0, 2.0, 3.0];
        k.solve(&mut b);
        let x = [b[0], b[1], b[2]];
        let r = [
            4.0 * x[0] + x[1],
            x[0] + 3.0 * x[1] + x[2],
            x[1] + 2.0 * x[2],
        ];
        for (a, e) in r.iter().zip([1.0, 2.0, 3.0]) {
            assert!((a - e).abs() < 1e-12);
        }
    }

    /// A grid of springs with a few long-range ties, solved in minimum-degree order: the
    /// residual of the original system vanishes and the order is a permutation.
    #[test]
    fn sparse_ldl_matches_the_system_on_a_grid() {
        let (nx, ny) = (7, 5);
        let n = nx * ny;
        let at = |i: usize, j: usize| j * nx + i;
        let mut edges = vec![];
        for j in 0..ny {
            for i in 0..nx {
                if i + 1 < nx {
                    edges.push((at(i, j), at(i + 1, j)));
                }
                if j + 1 < ny {
                    edges.push((at(i, j), at(i, j + 1)));
                }
            }
        }
        edges.extend([
            (at(0, 0), at(6, 4)),
            (at(3, 0), at(3, 4)),
            (at(1, 1), at(5, 3)),
        ]);
        let pos = min_degree(n, &edges);
        let mut seen = vec![false; n];
        for &p in &pos {
            assert!(!seen[p], "position {p} given twice");
            seen[p] = true;
        }
        // a Laplacian of varying stiffness, grounded on the diagonal
        let mut dense = vec![vec![0.0; n]; n];
        let mut k = Sparse::new(n);
        for (e, &(a, b)) in edges.iter().enumerate() {
            let w = 1.0 + (e % 7) as f64 * 0.37;
            let (pa, pb) = (pos[a], pos[b]);
            for (i, j, v) in [(pa, pa, w), (pb, pb, w), (pa, pb, -w)] {
                k.add(i, j, v);
                dense[i][j] += v;
                if i != j {
                    dense[j][i] += v;
                }
            }
        }
        for i in 0..n {
            k.add(i, i, 0.5);
            dense[i][i] += 0.5;
        }
        let (f, weak) = Ldl::factor(&k.compress(), 1e12);
        assert!(weak.is_empty());
        let b: Vec<f64> = (0..n).map(|i| ((i * 13) % 11) as f64 - 5.0).collect();
        let mut x = b.clone();
        f.solve(&mut x);
        for i in 0..n {
            let r: f64 = (0..n).map(|j| dense[i][j] * x[j]).sum::<f64>() - b[i];
            assert!(r.abs() < 1e-10, "row {i}: residual {r}");
        }
    }

    /// An equation with no stiffness is reported and restrained, wherever it is eliminated.
    #[test]
    fn sparse_ldl_reports_zero_pivots() {
        let mut k = Sparse::new(3);
        k.add(0, 0, 2.0);
        k.add(0, 2, 1.0);
        k.add(2, 2, 3.0);
        let (f, weak) = Ldl::factor(&k.compress(), 1e12);
        assert_eq!(weak, vec![1]);
        let mut b = [1.0, 0.0, 2.0];
        f.solve(&mut b);
        assert!((2.0 * b[0] + b[2] - 1.0).abs() < 1e-12);
        assert!((b[0] + 3.0 * b[2] - 2.0).abs() < 1e-12);
        assert_eq!(b[1], 0.0);
    }

    /// Dense blocks of 6 equations per joint on a 3D grid, ordered by minimum degree (wide
    /// supernodes and many updates between them): the residual of the original system
    /// vanishes, and a joint with an equation that has no stiffness is reported and restrained.
    #[test]
    fn supernodal_ldl_matches_dense_on_joint_blocks() {
        let (nx, ny, nz) = (4, 3, 3);
        let nn = nx * ny * nz;
        let at = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
        let mut edges = vec![];
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    if i + 1 < nx {
                        edges.push((at(i, j, k), at(i + 1, j, k)));
                    }
                    if j + 1 < ny {
                        edges.push((at(i, j, k), at(i, j + 1, k)));
                    }
                    if k + 1 < nz {
                        edges.push((at(i, j, k), at(i, j, k + 1)));
                    }
                }
            }
        }
        let pos = min_degree(nn, &edges);
        let n = 6 * nn;
        // a pseudo-random symmetric positive definite element matrix per edge
        let mut seed = 7u64;
        let mut rnd = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5
        };
        let mut dense = vec![vec![0.0; n]; n];
        let mut k = Sparse::new(n);
        let dead = 6 * pos[at(1, 1, 1)] + 3; // no stiffness at all on this equation
        for &(a, b) in &edges {
            let g: Vec<Vec<f64>> = (0..12).map(|_| (0..12).map(|_| rnd()).collect()).collect();
            let dofs: Vec<usize> = (0..6)
                .map(|d| 6 * pos[a] + d)
                .chain((0..6).map(|d| 6 * pos[b] + d))
                .collect();
            for i in 0..12 {
                for j in 0..12 {
                    let (gi, gj) = (dofs[i], dofs[j]);
                    if gi == dead || gj == dead {
                        continue;
                    }
                    // GᵀG is positive semi-definite
                    let v: f64 = (0..12).map(|t| g[t][i] * g[t][j]).sum();
                    dense[gi][gj] += v;
                    if gi <= gj {
                        k.add(gi, gj, v);
                    }
                }
            }
        }
        for i in 0..n {
            if i != dead {
                k.add(i, i, 0.1);
                dense[i][i] += 0.1;
            }
        }
        let (f, weak) = Ldl::factor(&k.compress(), 1e12);
        assert_eq!(weak, vec![dead]);
        assert!(f.stored() > 0);
        let b: Vec<f64> = (0..n).map(|i| ((i * 13) % 11) as f64 - 5.0).collect();
        let mut x = b.clone();
        f.solve(&mut x);
        let scale = b.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        for i in 0..n {
            if i == dead {
                continue;
            }
            let r: f64 = (0..n).map(|j| dense[i][j] * x[j]).sum::<f64>() - b[i];
            assert!(r.abs() < 1e-8 * scale, "row {i}: residual {r}");
        }
        assert!(x[dead].abs() < 1e-9);
    }

    #[test]
    fn empty_and_diagonal_systems() {
        let (f, weak) = Ldl::factor(&Sparse::new(0).compress(), 1.0);
        assert!(weak.is_empty());
        f.solve(&mut []);
        let mut k = Sparse::new(4);
        for i in 0..4 {
            k.add(i, i, (i + 1) as f64);
        }
        let (f, _) = Ldl::factor(&k.compress(), 1.0);
        let mut b = [1.0, 2.0, 3.0, 4.0];
        f.solve(&mut b);
        assert_eq!(b, [1.0; 4]);
    }

    /// The iterative solver gives the direct solution; on a singular matrix (a mechanism) it
    /// gives up and the direct factorization takes over and reports the zero pivot.
    #[test]
    fn iterative_solver_matches_direct_and_falls_back() {
        let (nx, ny) = (12, 9);
        let n = nx * ny;
        let at = |i: usize, j: usize| j * nx + i;
        let mut edges = vec![];
        for j in 0..ny {
            for i in 0..nx {
                if i + 1 < nx {
                    edges.push((at(i, j), at(i + 1, j)));
                }
                if j + 1 < ny {
                    edges.push((at(i, j), at(i, j + 1)));
                }
            }
        }
        let build = |grounded: bool| {
            let mut k = Sparse::new(n);
            for (e, &(a, b)) in edges.iter().enumerate() {
                let w = 1.0 + (e % 5) as f64;
                k.add(a, a, w);
                k.add(b, b, w);
                k.add(a, b, -w);
            }
            if grounded {
                k.add(0, 0, 1.0);
            }
            k.compress()
        };
        let blocks: Vec<usize> = (0..n).step_by(3).collect();
        let b: Vec<f64> = (0..n).map(|i| ((i * 7) % 5) as f64 - 2.0).collect();

        let (direct, _) = Factor::with_limit(build(true), 1e12, &blocks, f64::INFINITY);
        let (iter, weak) = Factor::with_limit(build(true), 1e12, &blocks, 0.0);
        assert!(!direct.is_iterative() && iter.is_iterative() && weak.is_empty());
        let (mut x1, mut x2) = (b.clone(), b.clone());
        direct.solve(&mut x1);
        iter.solve(&mut x2);
        for (a, c) in x1.iter().zip(&x2) {
            assert!((a - c).abs() < 1e-8 * (1.0 + a.abs()), "{a} vs {c}");
        }
        assert!(iter.late_weak().is_empty());

        // floating (no ground) under unbalanced loads: CG cannot converge
        let (iter, _) = Factor::with_limit(build(false), 1e12, &blocks, 0.0);
        let mut x = b.clone();
        x[0] += 1.0;
        iter.solve(&mut x);
        assert_eq!(iter.late_weak().len(), 1);
        assert!(x.iter().all(|v| v.is_finite()));
    }
}
