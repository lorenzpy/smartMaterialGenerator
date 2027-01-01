// SPDX-License-Identifier: AGPL-3.0-only
//! Fine-mesh path: weld → decimate keeps a closed manifold within tolerance;
//! the STEP writer emits one shell with a face per triangle.

use filasim_core::decimate::{decimate, weld_vertices, DecimateOpts};
use filasim_core::mesh::primitives;
use filasim_core::stepout::write_faceted_step;
use std::collections::HashMap;

fn soup(r: f32, segs: usize, rings: usize) -> (Vec<f32>, Vec<u32>) {
    let m = primitives::sphere([0.0; 3], r, segs, rings);
    let mut pos = Vec::new();
    let mut idx = Vec::new();
    for t in &m.tris {
        for k in 0..3 {
            idx.push((pos.len() / 3) as u32);
            pos.extend_from_slice(&t[3 * k..3 * k + 3]);
        }
    }
    (pos, idx)
}

fn closed_and_volume(pos: &[f32], idx: &[u32]) -> (bool, f64) {
    let mut e: HashMap<(u32, u32), i32> = HashMap::new();
    let mut vol = 0.0;
    for t in idx.chunks_exact(3) {
        for k in 0..3 {
            *e.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
        }
        let p = |i: u32| [pos[3 * i as usize] as f64, pos[3 * i as usize + 1] as f64, pos[3 * i as usize + 2] as f64];
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        vol += (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0;
    }
    let closed = e.iter().all(|(&(a, b), &n)| n == 1 && e.get(&(b, a)) == Some(&1));
    (closed, vol)
}

#[test]
fn decimate_sphere_stays_closed_and_within_tolerance() {
    let (mut pos, mut idx) = soup(10.0, 96, 48);
    weld_vertices(&mut pos, &mut idx, 1e-5);
    let (closed0, v0) = closed_and_volume(&pos, &idx);
    assert!(closed0, "welded sphere must be closed");
    let n0 = idx.len() / 3;
    let collapses = decimate(&mut pos, &mut idx, &DecimateOpts { tolerance_mm: 0.05, max_edge_mm: 3.0 });
    let (closed1, v1) = closed_and_volume(&pos, &idx);
    assert!(collapses > 0 && idx.len() / 3 < n0 / 2, "should reduce a lot: {} -> {}", n0, idx.len() / 3);
    assert!(closed1, "decimated mesh must stay a closed manifold");
    assert!((v1 - v0).abs() / v0 < 0.01, "volume drift {:.3}%", 100.0 * (v1 - v0).abs() / v0);
    // every vertex stays near the sphere surface (distance error ≲ tolerance)
    let worst = (0..pos.len() / 3)
        .map(|i| (((pos[3 * i] as f64).powi(2) + (pos[3 * i + 1] as f64).powi(2) + (pos[3 * i + 2] as f64).powi(2)).sqrt() - 10.0).abs())
        .fold(0.0, f64::max);
    assert!(worst < 0.2, "vertex deviation {worst}");
}

#[test]
fn step_has_one_face_per_triangle() {
    let (mut pos, mut idx) = soup(5.0, 24, 12);
    weld_vertices(&mut pos, &mut idx, 1e-5);
    let step = write_faceted_step(&pos, &idx, "test part");
    assert_eq!(step.matches("=ADVANCED_FACE(").count(), idx.len() / 3);
    assert_eq!(step.matches("=MANIFOLD_SOLID_BREP(").count(), 1);
    assert!(step.starts_with("ISO-10303-21;") && step.trim_end().ends_with("END-ISO-10303-21;"));
}
