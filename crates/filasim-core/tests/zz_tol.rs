// SPDX-License-Identifier: AGPL-3.0-only
// Fork-local probe (ignored): compliance error + iterations vs solve tolerance on a jagged part.
use filasim_core::{pad_for_levels, solve::solve_cached, NodeProblem, SolveSettings, VoxelGrid};
use filasim_core::simp::build_eps;
use std::time::Instant;

#[test]
#[ignore]
fn tol_sweep() {
  for &want in &[3usize, 4, 5, 6] {
    println!("== max_levels {want}");
    let (nx, ny, nz) = (72usize, 40usize, 40usize);
    let (mut g, levels) = pad_for_levels(&VoxelGrid::solid_box(nx, ny, nz, 1.0), want);
    // hook-like: carve a hole + thin neck, with jagged noise
    let mut seed = 12345u64;
    for cz in 0..nz { for cy in 0..ny { for cx in 0..nx {
        let i = (cz * g.ny + cy) * g.nx + cx;
        let (fx, fy) = (cx as f64, cy as f64);
        let hole = ((fx - 50.0).powi(2) + (fy - 20.0).powi(2)).sqrt() < 12.0;
        let neck = cx > 18 && cx < 36 && (cy < 14 || cy > 26);
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let jag = (seed >> 33) % 40 == 0 && cx > 30;
        if hole || neck || jag { g.scale[i] = 0.0; }
        else if cz == 0 && (seed >> 40) % 3 == 0 { g.scale[i] = 0.5; }
    }}}
    let (mx, my) = (g.nx + 1, g.ny + 1);
    let node = |x: usize, y: usize, z: usize| ((z * my + y) * mx + x) as u32;
    let (mut fixed, mut forces) = (Vec::new(), Vec::new());
    for z in 0..=nz { for y in 0..=ny { fixed.push(node(0, y, z)); } }
    for z in 0..=nz { forces.push((node(nx, 20, z), [0.0, -5.0, -3.0])); }
    let problem = NodeProblem { fixed, springs: vec![], forces, rigid: vec![], prescribed: vec![] };
    let s = SolveSettings { max_levels: want, ..SolveSettings::default() };
    let cells: Vec<u32> = (0..g.cell_count() as u32).filter(|&i| g.scale[i as usize] > 0.0).collect();
    let mut x = vec![0.4f64; cells.len()];
    for (k, v) in x.iter_mut().enumerate() { if k % 7 == 0 { *v = 1.0; } else if k % 3 == 0 { *v = 0.15; } }
    let eps = |g: &VoxelGrid| build_eps(g, &[], &cells, &vec![1.0f32; cells.len()], &x, 2.0, 1.0);
    let mut reference = 0.0;
    for &tol in &[1e-7, 5e-4] {
        let mut slot = None;
        let t0 = Instant::now();
        let r = solve_cached(&mut slot, &g, levels, &problem, &s, eps(&g), tol, 3000).unwrap();
        if tol == 1e-7 { reference = r.compliance; }
        println!("tol {tol:8.0e}  it {:4}  c-rel-err {:.2e}  {:.2}s", r.stats.iterations, (r.compliance / reference - 1.0).abs(), t0.elapsed().as_secs_f64());
    }
  }
}
