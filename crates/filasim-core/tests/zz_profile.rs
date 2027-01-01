// SPDX-License-Identifier: AGPL-3.0-only
// Fork-local timing probe (ignored by default): cost of one eval of the multi-material context.
use filasim_core::materials::{MaterialMap, MaterialProps};
use filasim_core::mmgen::MgContext;
use filasim_core::{pad_for_levels, NodeProblem, SolveSettings, VoxelGrid};
use std::time::Instant;

#[test]
#[ignore]
fn eval_cost_vs_cells() {
    for &(nx, ny, nz) in &[(20usize, 8usize, 8usize), (30, 10, 10), (40, 12, 12)] {
        let (mut g, levels) = pad_for_levels(&VoxelGrid::solid_box(nx, ny, nz, 1.0), 5);
        for cz in 0..g.nz { for cy in 0..g.ny { for cx in 0..g.nx {
            if cx >= nx || cy >= ny || cz >= nz { g.scale[(cz * g.ny + cy) * g.nx + cx] = 0.0; }
        }}}
        let (mx, my) = (g.nx + 1, g.ny + 1);
        let node = |x: usize, y: usize, z: usize| ((z * my + y) * mx + x) as u32;
        let (mut fixed, mut forces) = (Vec::new(), Vec::new());
        for z in 0..=nz { for y in 0..=ny {
            fixed.push(node(0, y, z));
            forces.push((node(nx, y, z), [0.0, 0.0, -30.0 / ((ny + 1) * (nz + 1)) as f64]));
        }}
        let problem = NodeProblem { fixed, springs: vec![], forces, rigid: vec![], prescribed: vec![] };
        let table = vec![MaterialProps::test_pla().with_layer_limit(30.0), MaterialProps::test_asa().with_layer_limit(25.0), MaterialProps::test_tpu().with_layer_limit(20.0)];
        let start = MaterialMap::uniform(&g, table, 0, 0);
        let base = SolveSettings { tol: 1e-4, max_iter: 300, ..Default::default() };
        let mut ctx = MgContext::new(&g, levels, &problem, &start, &[], base).unwrap();
        ctx.set_layer_adhesion(true, 0.6);
        let (n, nm) = (g.cell_count(), 3);
        let mut rho = vec![0.0; n * nm];
        for i in 0..n { if g.scale[i] > 0.0 { rho[i*nm] = 0.5; rho[i*nm+1] = 0.3; rho[i*nm+2] = 0.2; } }
        let solid = g.scale.iter().filter(|&&s| s > 0.0).count();
        for k in 0..3 {
            let t0 = Instant::now();
            let _ = ctx.eval(&rho, 2.0, 8.0, k > 0).unwrap();
            println!("solid {solid:6}  eval#{k} (risk={}) {:.2}s", k > 0, t0.elapsed().as_secs_f64());
        }
    }
}
