// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Stefan Hermann (CNC Kitchen) <stefan@cnckitchen.com>
// Modified since 2027-01-01 for smartMaterialGenerator, see NOTICE.md

//! 8-node hexahedral element for linear elasticity on a regular voxel grid.
//! One reference stiffness matrix KE per grid level (unit cube scaled by h and
//! E), scaled per cell by a relative stiffness factor — the standard
//! matrix-free topology-optimization formulation.

/// Local node order (isoparametric signs). Must stay consistent with
/// NODE_OFFSETS and everything that gathers/scatters cell DOFs.
pub const NODE_SIGNS: [[f64; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [1.0, -1.0, -1.0],
    [1.0, 1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [1.0, -1.0, 1.0],
    [1.0, 1.0, 1.0],
    [-1.0, 1.0, 1.0],
];

/// Grid offset (dx,dy,dz) of local node l relative to the cell's min corner.
pub const NODE_OFFSETS: [[usize; 3]; 8] = [
    [0, 0, 0],
    [1, 0, 0],
    [1, 1, 0],
    [0, 1, 0],
    [0, 0, 1],
    [1, 0, 1],
    [1, 1, 1],
    [0, 1, 1],
];

/// Element stiffness matrix (24x24) for an h-sized cube, Young's modulus `e`,
/// Poisson ratio `nu`. Full 2x2x2 Gauss integration.
pub fn ke_hex(e: f64, nu: f64, h: f64) -> [[f64; 24]; 24] {
    ke_hex_aniso(e, nu, [h, h, h])
}

/// Element stiffness matrix for a RECTANGULAR BRICK `hv = [hx, hy, hz]`.
///
/// The multigrid hierarchy semicoarsens: a level that halves only x and y (a
/// plate too thin to coarsen through-thickness) has brick cells, and a brick's
/// KE is NOT a scalar multiple of a cube's — the `×2` shortcut that works for
/// uniform coarsening does not apply, so the brick KE is integrated directly.
/// `hv = [h, h, h]` reproduces [`ke_hex`] exactly.
pub fn ke_hex_aniso(e: f64, nu: f64, hv: [f64; 3]) -> [[f64; 24]; 24] {
    ke_hex_c(&iso_stiffness(e, nu), hv)
}

/// Isotropic 6×6 stiffness (engineering strain order xx yy zz xy yz zx).
pub fn iso_stiffness(e: f64, nu: f64) -> [[f64; 6]; 6] {
    let lam = e * nu / ((1.0 + nu) * (1.0 - 2.0 * nu));
    let mu = e / (2.0 * (1.0 + nu));
    let mut c = [[0.0f64; 6]; 6];
    for i in 0..3 {
        for j in 0..3 {
            c[i][j] = lam;
        }
        c[i][i] = lam + 2.0 * mu;
        c[i + 3][i + 3] = mu;
    }
    c
}

/// Isotropic stiffness in which stress across the layers (σzz, τyz, τzx) counts
/// `1/√weight` times in the strain energy. With `weight = (strength across / strength
/// along the layers)²` equal energy means equally close to failure, so a stiffness
/// optimizer turns its members out of the weak direction. For the layout only:
/// displacements under it are not those of the part.
pub fn layered_stiffness(e: f64, nu: f64, weight: f64) -> [[f64; 6]; 6] {
    let mut c = iso_stiffness(e, nu);
    let scale = |i: usize| if matches!(i, 2 | 4 | 5) { weight.sqrt() } else { 1.0 };
    for (i, row) in c.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v *= scale(i) * scale(j);
        }
    }
    c
}

/// Element stiffness matrix for an ARBITRARY material tensor `c` on a
/// rectangular brick `hv`. The generalization that lets a cell carry a
/// transverse-isotropic infill tensor (DESIGN §22) instead of an isotropic one:
/// the BᵀCB integration below never assumed `c` was isotropic, only the
/// construction of `c` did. Strain order is engineering xx yy zz xy yz zx —
/// `c` must be given in the same order (see [`crate::ti`]).
pub fn ke_hex_c(c: &[[f64; 6]; 6], hv: [f64; 3]) -> [[f64; 24]; 24] {
    let [hx, hy, hz] = hv;
    let g = 1.0 / 3.0f64.sqrt();
    let mut ke = [[0.0f64; 24]; 24];
    let detj_w = hx * hy * hz / 8.0; // |J| * gauss weight (w=1)

    for gp in 0..8 {
        let (xi, eta, zeta) =
            (g * NODE_SIGNS[gp][0], g * NODE_SIGNS[gp][1], g * NODE_SIGNS[gp][2]);
        // dN/dx for each node (J = diag(hx,hy,hz)/2 on an axis-aligned brick)
        let mut dndx = [[0.0f64; 3]; 8];
        for l in 0..8 {
            let [sx, sy, sz] = NODE_SIGNS[l];
            dndx[l][0] = (2.0 / hx) * sx * (1.0 + eta * sy) * (1.0 + zeta * sz) / 8.0;
            dndx[l][1] = (2.0 / hy) * sy * (1.0 + xi * sx) * (1.0 + zeta * sz) / 8.0;
            dndx[l][2] = (2.0 / hz) * sz * (1.0 + xi * sx) * (1.0 + eta * sy) / 8.0;
        }
        // B matrix, engineering strain order: xx yy zz xy yz zx
        let mut b = [[0.0f64; 24]; 6];
        for l in 0..8 {
            let col = 3 * l;
            b[0][col] = dndx[l][0];
            b[1][col + 1] = dndx[l][1];
            b[2][col + 2] = dndx[l][2];
            b[3][col] = dndx[l][1];
            b[3][col + 1] = dndx[l][0];
            b[4][col + 1] = dndx[l][2];
            b[4][col + 2] = dndx[l][1];
            b[5][col] = dndx[l][2];
            b[5][col + 2] = dndx[l][0];
        }
        // ke += B^T C B * detj_w
        let mut cb = [[0.0f64; 24]; 6];
        for k in 0..6 {
            for j in 0..24 {
                let mut s = 0.0;
                for m in 0..6 {
                    s += c[k][m] * b[m][j];
                }
                cb[k][j] = s;
            }
        }
        for i in 0..24 {
            for j in 0..24 {
                let mut s = 0.0;
                for k in 0..6 {
                    s += b[k][i] * cb[k][j];
                }
                ke[i][j] += detj_w * s;
            }
        }
    }
    ke
}

/// The 8 per-node 3x3 diagonal blocks of KE (for block-Jacobi smoothing).
pub fn ke_diag_blocks(ke: &[[f64; 24]; 24]) -> [[[f64; 3]; 3]; 8] {
    let mut blocks = [[[0.0f64; 3]; 3]; 8];
    for l in 0..8 {
        for r in 0..3 {
            for cc in 0..3 {
                blocks[l][r][cc] = ke[3 * l + r][3 * l + cc];
            }
        }
    }
    blocks
}

/// Invert a (well-conditioned SPD) 3x3 matrix; returns None when singular.
pub fn invert3(m: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det.abs() < 1e-300 {
        return None;
    }
    let inv_det = 1.0 / det;
    let mut inv = [[0.0f64; 3]; 3];
    inv[0][0] = (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv_det;
    inv[0][1] = (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv_det;
    inv[0][2] = (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv_det;
    inv[1][0] = (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv_det;
    inv[1][1] = (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv_det;
    inv[1][2] = (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv_det;
    inv[2][0] = (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv_det;
    inv[2][1] = (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv_det;
    inv[2][2] = (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv_det;
    Some(inv)
}

#[cfg(test)]
mod layer_tests {
    use super::*;

    /// Strain energy per volume under a stress, ½ σᵀ C⁻¹ σ, by Gauss elimination.
    fn energy(c: &[[f64; 6]; 6], stress: [f64; 6]) -> f64 {
        let (mut a, mut x) = (*c, stress);
        for p in 0..6 {
            for r in 0..6 {
                if r != p {
                    let f = a[r][p] / a[p][p];
                    for k in 0..6 {
                        a[r][k] -= f * a[p][k];
                    }
                    x[r] -= f * x[p];
                }
            }
        }
        (0..6).map(|i| 0.5 * stress[i] * x[i] / a[i][i]).sum()
    }

    #[test]
    fn equal_energy_means_equally_close_to_failure() {
        // 25 MPa across and 35 MPa along the layers: both at their limit store the same energy
        let c = layered_stiffness(2681.0, 0.35, (25f64 / 35.0).powi(2));
        let along = energy(&c, [35.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let across = energy(&c, [0.0, 0.0, 25.0, 0.0, 0.0, 0.0]);
        assert!((along - 0.5 * 35.0 * 35.0 / 2681.0).abs() < 1e-9 && (across / along - 1.0).abs() < 1e-9);
        // The same for shear: within the layers as before, between them by the same ratio lower
        let within = energy(&c, [0.0, 0.0, 0.0, 14.0, 0.0, 0.0]);
        let between = energy(&c, [0.0, 0.0, 0.0, 0.0, 10.0, 0.0]);
        assert!((between / within - 1.0).abs() < 1e-9);
        assert_eq!(layered_stiffness(2681.0, 0.35, 1.0), iso_stiffness(2681.0, 0.35));
    }
}
