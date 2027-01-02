// SPDX-License-Identifier: AGPL-3.0-only
// New file in smartMaterialGenerator, see NOTICE.md
//! Linear buckling: by which factor the loads may grow until the straight shape gives way.
//!
//! Solves `K φ = f · (−K_σ) φ` for the smallest positive load factors `f`, with the stiffness `K` of the static solve
//! and the geometric stiffness `K_σ` of the stresses it found. The eigenproblem is turned round, `(−K_σ) φ = μ K φ` with
//! `μ = 1/f`, because `K` is positive definite and `K_σ` is not; its largest `μ` come from a block conjugate gradient
//! iteration (LOBPCG) whose preconditioner is the multigrid cycle of the static solve.
//!
//! The result is the factor of the ideal, elastic part. Bent members, creep and yielding make a real one give way
//! earlier, so a factor just above 1 is no proof of safety.

use crate::cutcell::CutGeometry;
use crate::fem::{iso_stiffness, NODE_OFFSETS, NODE_SIGNS};
use crate::mg::MgSolver;
use crate::modal::{combine, gather, gram_sym, jacobi_eig, random_vec, scatter};
use crate::solve::SolveError;
use crate::voxel::VoxelGrid;

/// Columns carried along beyond the wanted shapes; they take up the neighbours in the spectrum.
const GUARD: usize = 2;
/// Most rounds of the iteration.
const ROUNDS: usize = 150;
/// A shape counts as found when its residual is this small; the error of the factor is about the square of it.
const RESIDUAL: f64 = 0.02;
/// Directions that add less than this to the others are left out.
const DEPENDENT: f64 = 1e-9;

/// One way the part gives way.
pub struct Shape {
    /// The loads times this number reach it.
    pub factor: f64,
    /// Displacements (three per node of the grid), scaled so that the shape stores the elastic energy ½.
    pub u: Vec<f64>,
}

pub struct Buckling {
    /// Smallest factor first; empty if nothing is under enough compression to give way.
    pub shapes: Vec<Shape>,
    pub converged: bool,
    pub rounds: usize,
}

/// `(h/2)·dN/dx` of the eight corners at a local point.
fn gradients(at: [f64; 3]) -> [[f64; 3]; 8] {
    std::array::from_fn(|l| {
        let s = NODE_SIGNS[l];
        let part = [0, 1, 2].map(|d| 1.0 + at[d] * s[d]);
        [s[0] * part[1] * part[2] / 8.0, s[1] * part[0] * part[2] / 8.0, s[2] * part[0] * part[1] / 8.0]
    })
}

/// Coefficients of `∂N_a/∂x_i · ∂N_b/∂x_j` for the 27 moments of [`CutGeometry`], as `[moment][3i + j][8a + b]`.
fn products() -> Vec<[[f64; 64]; 9]> {
    // Along each axis a shape function is ½(1 + s·ξ), its derivative s/2
    let line = |l: usize, d: usize, derived: bool| {
        let s = NODE_SIGNS[l][d];
        if derived { [0.5 * s, 0.0] } else { [0.5, 0.5 * s] }
    };
    let mut out = vec![[[0.0; 64]; 9]; 27];
    for ij in 0..9 {
        for ab in 0..64 {
            let axis: [[f64; 3]; 3] = std::array::from_fn(|d| {
                let (p, q) = (line(ab / 8, d, ij / 3 == d), line(ab % 8, d, ij % 3 == d));
                [p[0] * q[0], p[0] * q[1] + p[1] * q[0], p[1] * q[1]]
            });
            for (m, out) in out.iter_mut().enumerate() {
                out[ij][ab] = axis[0][m / 9] * axis[1][m / 3 % 3] * axis[2][m % 3];
            }
        }
    }
    out
}

fn nodes(grid: &VoxelGrid, cell: usize) -> [usize; 8] {
    let (x, y, z) = (cell % grid.nx, cell / grid.nx % grid.ny, cell / (grid.nx * grid.ny));
    NODE_OFFSETS.map(|[ox, oy, oz]| ((z + oz) * (grid.ny + 1) + y + oy) * (grid.nx + 1) + x + ox)
}

/// Strain xx yy zz xy yz zx at a local point of a cell. Shear is read at the middle: cells with straight edges show a
/// shear in bending that the part does not have.
fn strain(grid: &VoxelGrid, u: &[f64], cell: usize, at: [f64; 3]) -> [f64; 6] {
    let (here, middle) = (gradients(at), gradients([0.0; 3]));
    let mut e = [0.0; 6];
    for (l, n) in nodes(grid, cell).into_iter().enumerate() {
        let v = [u[3 * n], u[3 * n + 1], u[3 * n + 2]];
        for d in 0..3 {
            e[d] += here[l][d] * v[d];
        }
        e[3] += middle[l][1] * v[0] + middle[l][0] * v[1];
        e[4] += middle[l][2] * v[1] + middle[l][1] * v[2];
        e[5] += middle[l][0] * v[2] + middle[l][2] * v[0];
    }
    e.map(|e| e * 2.0 / grid.h)
}

fn times(c: &[[f64; 6]; 6], e: &[f64; 6]) -> [f64; 6] {
    std::array::from_fn(|i| (0..6).map(|j| c[i][j] * e[j]).sum())
}

/// `−K_σ`, one 8×8 block per cell that serves all three directions.
struct Geometric {
    cells: Vec<u32>,
    blocks: Vec<[f32; 64]>,
    /// Cells of even and of odd layers: within a group no two layers share a node.
    layers: [Vec<std::ops::Range<usize>>; 2],
}

impl Geometric {
    fn new(grid: &VoxelGrid, u: &[f64], eps: &[f32], cut: Option<&CutGeometry>, c: &[[f64; 6]; 6]) -> Self {
        let products = products();
        let of = |m: usize| [2.0, 0.0, 2.0 / 3.0][m];
        let full: [f32; 27] = std::array::from_fn(|m| (of(m / 9) * of(m / 3 % 3) * of(m % 3)) as f32);
        let whole: [[f64; 64]; 9] =
            std::array::from_fn(|ij| std::array::from_fn(|ab| (0..27).map(|m| full[m] as f64 * products[m][ij][ab]).sum()));
        let cells: Vec<u32> = (0..grid.cell_count()).filter(|&c| eps[c] > 0.0).map(|c| c as u32).collect();
        let mut blocks = vec![[0f32; 64]; cells.len()];
        crate::par::map_indexed(&mut blocks, |k| {
            let cell = cells[k] as usize;
            let moments = cut.and_then(|g| g.get(cell));
            // The stress in the middle of the material; a cut cell carries its share of material in the moments already
            let (at, share) = match moments {
                Some(m) => ([m[9], m[3], m[1]].map(|v| (v / m[0]) as f64), m[0] as f64 / 8.0),
                None => ([0.0; 3], 1.0),
            };
            let s = times(c, &strain(grid, u, cell, at)).map(|s| -s * eps[cell] as f64 / share * grid.h / 2.0);
            let tensor = [s[0], s[3], s[5], s[3], s[1], s[4], s[5], s[4], s[2]];
            std::array::from_fn(|ab| {
                let sum = |p: &[[f64; 64]; 9]| (0..9).map(|ij| tensor[ij] * p[ij][ab]).sum::<f64>();
                match moments {
                    Some(m) => m.iter().zip(&products).map(|(m, p)| *m as f64 * sum(p)).sum::<f64>() as f32,
                    None => sum(&whole) as f32,
                }
            })
        });
        let mut layers = [Vec::new(), Vec::new()];
        let mut from = 0;
        for layer in cells.chunk_by(|a, b| *a as usize / (grid.nx * grid.ny) == *b as usize / (grid.nx * grid.ny)) {
            layers[layer[0] as usize / (grid.nx * grid.ny) % 2].push(from..from + layer.len());
            from += layer.len();
        }
        Self { cells, blocks, layers }
    }

    fn apply(&self, grid: &VoxelGrid, x: &[f64], y: &mut [f64]) {
        y.fill(0.0);
        let y = crate::par::UnsafeSlice::new(y);
        for group in &self.layers {
            crate::par::for_each(group, |layer| {
                for k in layer.clone() {
                    let n = nodes(grid, self.cells[k] as usize);
                    for a in 0..8 {
                        let mut sum = [0f64; 3];
                        for b in 0..8 {
                            let g = self.blocks[k][8 * a + b] as f64;
                            (0..3).for_each(|d| sum[d] += g * x[3 * n[b] + d]);
                        }
                        // SAFETY: layers of one group are two cells apart and share no node.
                        (0..3).for_each(|d| unsafe { *y.get_mut(3 * n[a] + d) += sum[d] });
                    }
                }
            });
        }
    }
}

/// A block of vectors on the free directions with their products with both matrices.
#[derive(Default)]
struct Block {
    x: Vec<Vec<f64>>,
    k: Vec<Vec<f64>>,
    g: Vec<Vec<f64>>,
}

impl Block {
    fn append(&mut self, mut other: Block) {
        self.x.append(&mut other.x);
        self.k.append(&mut other.k);
        self.g.append(&mut other.g);
    }

    /// The `n` combinations of the columns with the largest `μ`, and the part of them that comes from the columns after
    /// the first `old`.
    fn best(&self, n: usize, old: usize) -> (Vec<f64>, Block, Block) {
        let q = self.x.len();
        let (kk, gg) = (gram_sym(&self.x, &self.k), gram_sym(&self.x, &self.g));
        // Every column to length one in the energy of K, then the independent directions among them
        let scale: Vec<f64> = (0..q).map(|i| 1.0 / kk[i * q + i].max(1e-300).sqrt()).collect();
        let scaled = |m: &[f64]| -> Vec<f64> { (0..q * q).map(|i| m[i] * scale[i / q] * scale[i % q]).collect() };
        let (kk, gg) = (scaled(&kk), scaled(&gg));
        let (size, axes) = jacobi_eig(&kk, q);
        let keep: Vec<usize> = (0..q).filter(|&i| size[i] > DEPENDENT).collect();
        let r = keep.len();
        let to = |i: usize, j: usize| axes[i * q + keep[j]] / size[keep[j]].sqrt();
        let mut small = vec![0.0; r * r];
        for a in 0..r {
            for b in a..r {
                let v: f64 = (0..q * q).map(|i| to(i / q, a) * gg[i] * to(i % q, b)).sum();
                small[a * r + b] = -v;
                small[b * r + a] = -v;
            }
        }
        let (theta, turn) = jacobi_eig(&small, r);
        let n = n.min(r);
        let mut c = vec![0.0; q * n];
        for i in 0..q {
            for j in 0..n {
                c[i * n + j] = scale[i] * (0..r).map(|a| to(i, a) * turn[a * r + j]).sum::<f64>();
            }
        }
        let mixed = |from: usize| {
            let len = self.x[0].len();
            let mix = |cols: &[Vec<f64>]| {
                let mut out = vec![vec![0.0; len]; n];
                combine(cols, &c, n, from, 0, &mut out);
                out
            };
            Block { x: mix(&self.x), k: mix(&self.k), g: mix(&self.g) }
        };
        let step = if old < q { mixed(old) } else { Block::default() };
        (theta[..n].iter().map(|t| -t).collect(), mixed(0), step)
    }
}

/// The `count` smallest load factors of the static solution `u` with the cell shares `eps` that `solver` holds.
///
/// `cut` are the exact boundary cells if the solve used them. Only for a part of one solid material.
pub fn analyze(
    solver: &mut MgSolver,
    grid: &VoxelGrid,
    u: &[f64],
    cut: Option<&CutGeometry>,
    e0: f64,
    nu: f64,
    count: usize,
) -> Result<Buckling, SolveError> {
    let eps = solver.eps_exact().to_vec();
    let geometric = Geometric::new(grid, u, &eps, cut, &iso_stiffness(e0, nu));
    let fixed = solver.levels[0].constrained.clone();
    let free: Vec<usize> = (0..fixed.len()).filter(|&i| !fixed[i]).collect();
    if free.is_empty() {
        return Err(SolveError::NoSolidCells);
    }
    let (mut wide, mut wide_out) = (vec![0.0; fixed.len()], vec![0.0; fixed.len()]);
    let mut images = |solver: &MgSolver, x: Vec<Vec<f64>>| -> Block {
        let mut block = Block::default();
        for x in x {
            let (mut k, mut g) = (vec![0.0; free.len()], vec![0.0; free.len()]);
            scatter(&free, &x, &mut wide);
            solver.apply_k(&wide, &mut wide_out);
            gather(&free, &wide_out, &mut k);
            geometric.apply(grid, &wide, &mut wide_out);
            gather(&free, &wide_out, &mut g);
            block.x.push(x);
            block.k.push(k);
            block.g.push(g);
        }
        block
    };
    let (mut rough, mut smooth) = (vec![0.0; fixed.len()], vec![0.0; fixed.len()]);
    let mut smoothed = |solver: &mut MgSolver, r: &[f64]| -> Vec<f64> {
        let mut z = vec![0.0; free.len()];
        scatter(&free, r, &mut rough);
        solver.precondition(&rough, &mut smooth);
        gather(&free, &smooth, &mut z);
        z
    };

    let count = count.clamp(1, free.len());
    let width = (count + GUARD).min(free.len());
    // Noise through the multigrid cycle: what is left of it are the soft shapes
    let start = (0..width).map(|j| {
        let noise = random_vec(fixed.len(), &fixed, j as u32 + 1);
        let noise: Vec<f64> = free.iter().map(|&i| noise[i]).collect();
        smoothed(solver, &noise)
    });
    let start = start.collect();
    let (mut mu, mut now, _) = images(solver, start).best(width, width);
    let mut step = Block::default();
    let mut rounds = 0;
    let mut converged = false;
    while rounds < ROUNDS {
        rounds += 1;
        let mut next = Vec::with_capacity(now.x.len());
        let mut worst = 0f64;
        for (j, mu_j) in mu.iter().enumerate() {
            let (k, g) = (&now.k[j], &now.g[j]);
            let mut r = vec![0.0; free.len()];
            crate::par::chunks_mut_indexed64(&mut r, crate::par::CHUNK64, |from, r| {
                r.iter_mut().enumerate().for_each(|(i, r)| *r = g[from + i] - mu_j * k[from + i]);
            });
            let w = smoothed(solver, &r);
            if j < count {
                // Against the largest of all, so that shapes that never give way end the search as well
                worst = worst.max(crate::par::dot64(&r, &w).max(0.0).sqrt() / mu[0].abs().max(1e-300));
            }
            next.push(w);
        }
        if crate::cancel::requested() {
            return Err(SolveError::Cancelled);
        }
        if worst < RESIDUAL {
            converged = true;
            break;
        }
        let old = now.x.len();
        now.append(images(solver, next));
        now.append(std::mem::take(&mut step));
        (mu, now, step) = now.best(width, old);
    }
    let shapes = now.x.iter().zip(&mu).take(count).filter(|(_, mu)| **mu > 0.0).map(|(x, mu)| {
        let mut u = vec![0.0; fixed.len()];
        scatter(&free, x, &mut u);
        Shape { factor: 1.0 / mu, u }
    });
    Ok(Buckling { shapes: shapes.collect(), converged, rounds })
}

/// Elastic energy per volume (1/mm³, the whole shape stores ½) of a shape at the point `p` in world coordinates: where
/// it is high, more material holds the part straight best.
pub fn energy_density(grid: &VoxelGrid, u: &[f64], cell: usize, p: [f64; 3], e0: f64, nu: f64) -> f64 {
    let corner = [cell % grid.nx, cell / grid.nx % grid.ny, cell / (grid.nx * grid.ny)];
    let at = std::array::from_fn(|d| (2.0 * ((p[d] - grid.origin[d]) / grid.h - corner[d] as f64) - 1.0).clamp(-1.0, 1.0));
    let e = strain(grid, u, cell, at);
    0.5 * times(&iso_stiffness(e0, nu), &e).iter().zip(&e).map(|(s, e)| s * e).sum::<f64>()
}

/// Place of the node that moves most.
pub fn widest(grid: &VoxelGrid, u: &[f64]) -> [f64; 3] {
    let long = |n: &usize| (0..3).map(|d| u[3 * n + d] * u[3 * n + d]).sum::<f64>();
    let n = (0..u.len() / 3).max_by(|a, b| long(a).total_cmp(&long(b))).unwrap_or(0);
    let (mx, my) = (grid.nx + 1, grid.ny + 1);
    let at = [n % mx, n / mx % my, n / (mx * my)];
    std::array::from_fn(|d| grid.origin[d] + at[d] as f64 * grid.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solve::{grid_eps, pad_for_levels, solve_cached, NodeProblem, SolveSettings};

    const E: f64 = 2400.0;

    /// Smallest factors of a column of `n` cells clamped at x = 0 and pressed at the other end with 100 N.
    fn column(n: [usize; 3], h: f64) -> (Buckling, VoxelGrid) {
        let s = SolveSettings { e0: E, nu: 0.0, tol: 1e-8, ..Default::default() };
        let (grid, levels) = pad_for_levels(&VoxelGrid::solid_box(n[0], n[1], n[2], h), s.max_levels);
        let mut problem =
            NodeProblem { fixed: vec![], springs: vec![], forces: vec![], rigid: vec![], prescribed: vec![] };
        for z in 0..=n[2] {
            for y in 0..=n[1] {
                let node = |x: usize| (((z * (grid.ny + 1)) + y) * (grid.nx + 1) + x) as u32;
                let edge = |i: usize, n: usize| if i == 0 || i == n { 0.5 } else { 1.0 };
                let share = edge(y, n[1]) * edge(z, n[2]) / (n[1] * n[2]) as f64;
                problem.fixed.push(node(0));
                problem.forces.push((node(n[0]), [-100.0 * share, 0.0, 0.0]));
            }
        }
        let mut slot = None;
        let sol = solve_cached(&mut slot, &grid, levels, &problem, &s, grid_eps(&grid), 1e-8, 500).unwrap();
        let found = analyze(&mut slot.unwrap().solver, &grid, &sol.u, None, E, 0.0, 2).unwrap();
        (found, grid)
    }

    fn euler(l: f64, width: f64, thick: f64) -> f64 {
        std::f64::consts::PI.powi(2) * E * width * thick.powi(3) / 12.0 / (4.0 * l * l) / 100.0
    }

    #[test]
    fn a_clamped_column_gives_way_at_eulers_load() {
        let (found, grid) = column([80, 6, 4], 1.0);
        assert!(found.converged, "{} rounds", found.rounds);
        let f: Vec<f64> = found.shapes.iter().map(|s| s.factor).collect();
        eprintln!("{f:?} against {} and {}, {} rounds", euler(80.0, 6.0, 4.0), euler(80.0, 4.0, 6.0), found.rounds);
        // Cells with straight edges are too stiff in bending, by 1/(2n²) with n cells over the thickness
        let want = [euler(80.0, 6.0, 4.0) * (1.0 + 0.5 / 16.0), euler(80.0, 4.0, 6.0) * (1.0 + 0.5 / 36.0)];
        assert!((f[0] / want[0] - 1.0).abs() < 0.02 && (f[1] / want[1] - 1.0).abs() < 0.02);
        // It bends over the thin side, so the broad faces near the clamp hold most of the energy
        let cell = |y: usize, z: usize| (z * grid.ny + y) * grid.nx + 2;
        let density = |y: usize, z: usize, p| energy_density(&grid, &found.shapes[0].u, cell(y, z), p, E, 0.0);
        let (broad, narrow) = (density(3, 3, [2.5, 3.0, 4.0]), density(5, 2, [2.5, 6.0, 2.0]));
        assert!(broad > 20.0 * narrow, "{broad} {narrow}");
    }

    #[test]
    fn a_pulled_part_does_not_give_way() {
        let s = SolveSettings { e0: E, nu: 0.0, ..Default::default() };
        let (grid, levels) = pad_for_levels(&VoxelGrid::solid_box(20, 4, 4, 1.0), s.max_levels);
        let node = |x: usize, y: usize, z: usize| ((z * (grid.ny + 1) + y) * (grid.nx + 1) + x) as u32;
        let end: Vec<(usize, usize)> = (0..25).map(|i| (i % 5, i / 5)).collect();
        let problem = NodeProblem {
            fixed: end.iter().map(|&(y, z)| node(0, y, z)).collect(),
            springs: vec![],
            forces: end.iter().map(|&(y, z)| (node(20, y, z), [4.0, 0.0, 0.0])).collect(),
            rigid: vec![],
            prescribed: vec![],
        };
        let mut slot = None;
        let sol = solve_cached(&mut slot, &grid, levels, &problem, &s, grid_eps(&grid), 1e-8, 500).unwrap();
        let found = analyze(&mut slot.unwrap().solver, &grid, &sol.u, None, E, 0.0, 1).unwrap();
        // Only the squeezed corners next to the clamp could, far beyond any load of interest
        eprintln!("{:?} {}", found.shapes.iter().map(|s| s.factor).collect::<Vec<_>>(), found.rounds);
        assert!(found.shapes.iter().all(|s| s.factor > 1000.0));
    }
}
