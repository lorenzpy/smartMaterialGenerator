// SPDX-License-Identifier: AGPL-3.0-only
//! Error-bounded mesh decimation (quadric edge collapse, Garland–Heckbert).
//!
//! Used on the fine isosurface of an optimized shape: the optimizer's cell
//! size no longer dictates the mesh size — the caller picks a deviation
//! tolerance (mm) and gets the fewest triangles that stay within roughly that
//! distance of the original surface. Keeps the mesh closed and manifold (link
//! condition) and refuses collapses that flip a triangle.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]); // symmetric 4x4: a b c d / e f g / h i / j

impl Quadric {
    fn plane(n: [f64; 3], d: f64, w: f64) -> Self {
        let [a, b, c] = n;
        Quadric([a * a, a * b, a * c, a * d, b * b, b * c, b * d, c * c, c * d, d * d].map(|x| x * w))
    }
    fn add(&mut self, o: &Quadric) {
        for i in 0..10 {
            self.0[i] += o.0[i];
        }
    }
    fn error(&self, p: [f64; 3]) -> f64 {
        let q = &self.0;
        let (x, y, z) = (p[0], p[1], p[2]);
        (q[0] * x * x + 2.0 * q[1] * x * y + 2.0 * q[2] * x * z + 2.0 * q[3] * x + q[4] * y * y + 2.0 * q[5] * y * z + 2.0 * q[6] * y + q[7] * z * z + 2.0 * q[8] * z + q[9])
            .max(0.0)
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub struct DecimateOpts {
    /// Allowed deviation from the input surface, mm (root of the quadric error).
    pub tolerance_mm: f64,
    /// Never create an edge longer than this (mm); 0 = unlimited. Keeps flat
    /// regions from collapsing into a few huge triangles that cannot follow
    /// the curvature of the neighbouring surface.
    pub max_edge_mm: f64,
}

/// Decimate in place. Returns the number of collapses performed.
pub fn decimate(positions: &mut Vec<f32>, indices: &mut Vec<u32>, opts: &DecimateOpts) -> usize {
    let nv = positions.len() / 3;
    let nf = indices.len() / 3;
    if nf < 8 || opts.tolerance_mm <= 0.0 {
        return 0;
    }
    let mut p: Vec<[f64; 3]> = (0..nv).map(|i| [positions[3 * i] as f64, positions[3 * i + 1] as f64, positions[3 * i + 2] as f64]).collect();
    let mut f: Vec<[u32; 3]> = indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    let mut alive = vec![true; nf];
    let mut vf: Vec<Vec<u32>> = vec![Vec::new(); nv];
    for (i, t) in f.iter().enumerate() {
        for &v in t {
            vf[v as usize].push(i as u32);
        }
    }
    let mut q = vec![Quadric::default(); nv];
    for t in &f {
        let n = cross(sub(p[t[1] as usize], p[t[0] as usize]), sub(p[t[2] as usize], p[t[0] as usize]));
        let area2 = dot(n, n).sqrt();
        if area2 < 1e-18 {
            continue;
        }
        let u = [n[0] / area2, n[1] / area2, n[2] / area2];
        let d = -dot(u, p[t[0] as usize]);
        let qq = Quadric::plane(u, d, 0.5 * area2 / 3.0);
        for &v in t {
            q[v as usize].add(&qq);
        }
    }
    // Quadric weights are area-weighted, so normalise to a distance² per unit area
    // by dividing by the vertex's incident area when comparing against the tolerance.
    let mut inc_area = vec![0f64; nv];
    for t in &f {
        let n = cross(sub(p[t[1] as usize], p[t[0] as usize]), sub(p[t[2] as usize], p[t[0] as usize]));
        let a = 0.5 * dot(n, n).sqrt();
        for &v in t {
            inc_area[v as usize] += a / 3.0;
        }
    }
    let tol2 = opts.tolerance_mm * opts.tolerance_mm;
    let max_e2 = if opts.max_edge_mm > 0.0 { opts.max_edge_mm * opts.max_edge_mm } else { f64::INFINITY };
    let mut ver = vec![0u32; nv];
    let mut heap: BinaryHeap<(Reverse<u64>, u32, u32, u32, u32)> = BinaryHeap::new();

    // cost + best position of collapsing (a,b); None when forbidden by edge length
    let eval = |a: usize, b: usize, p: &[[f64; 3]], q: &[Quadric], ia: &[f64]| -> Option<(f64, [f64; 3])> {
        let mut qq = q[a];
        qq.add(&q[b]);
        let area = (ia[a] + ia[b]).max(1e-12);
        let mid = [(p[a][0] + p[b][0]) * 0.5, (p[a][1] + p[b][1]) * 0.5, (p[a][2] + p[b][2]) * 0.5];
        let mut best = (qq.error(mid), mid);
        for c in [p[a], p[b]] {
            let e = qq.error(c);
            if e < best.0 {
                best = (e, c);
            }
        }
        Some((best.0 / area, best.1))
    };
    let neighbors = |v: usize, f: &[[u32; 3]], alive: &[bool], vf: &[Vec<u32>]| -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        for &fi in &vf[v] {
            if !alive[fi as usize] {
                continue;
            }
            for &w in &f[fi as usize] {
                if w as usize != v && !out.contains(&w) {
                    out.push(w);
                }
            }
        }
        out
    };
    let push_edge = |a: usize, b: usize, heap: &mut BinaryHeap<(Reverse<u64>, u32, u32, u32, u32)>, p: &[[f64; 3]], q: &[Quadric], ia: &[f64], ver: &[u32]| {
        let d = sub(p[a], p[b]);
        if dot(d, d) > max_e2 {
            return;
        }
        if let Some((c, _)) = eval(a, b, p, q, ia) {
            if c <= tol2 {
                heap.push((Reverse(c.to_bits()), a as u32, b as u32, ver[a], ver[b]));
            }
        }
    };
    for t in 0..nf {
        for k in 0..3 {
            let (a, b) = (f[t][k] as usize, f[t][(k + 1) % 3] as usize);
            if a < b {
                push_edge(a, b, &mut heap, &p, &q, &inc_area, &ver);
            }
        }
    }
    let mut collapses = 0usize;
    while let Some((_, a, b, va, vb)) = heap.pop() {
        let (a, b) = (a as usize, b as usize);
        if ver[a] != va || ver[b] != vb {
            continue;
        }
        let Some((cost, newp)) = eval(a, b, &p, &q, &inc_area) else { continue };
        if cost > tol2 {
            continue;
        }
        // faces on the edge and the link condition
        let shared: Vec<u32> = vf[a].iter().copied().filter(|&fi| alive[fi as usize] && f[fi as usize].contains(&(b as u32))).collect();
        if shared.len() != 2 {
            continue;
        }
        let na = neighbors(a, &f, &alive, &vf);
        let nb = neighbors(b, &f, &alive, &vf);
        let common = na.iter().filter(|x| nb.contains(x)).count();
        if common != 2 {
            continue;
        }
        // no flipped or collapsed triangle around either endpoint
        let mut ok = true;
        for &(v, other) in &[(a, b), (b, a)] {
            for &fi in &vf[v] {
                if !alive[fi as usize] || shared.contains(&fi) {
                    continue;
                }
                let t = f[fi as usize];
                let pos = |w: u32| if w as usize == v { newp } else { p[w as usize] };
                let (n0, n1) = (
                    cross(sub(p[t[1] as usize], p[t[0] as usize]), sub(p[t[2] as usize], p[t[0] as usize])),
                    cross(sub(pos(t[1]), pos(t[0])), sub(pos(t[2]), pos(t[0]))),
                );
                let (l0, l1) = (dot(n0, n0).sqrt(), dot(n1, n1).sqrt());
                if l1 < 1e-12 || l0 < 1e-12 || dot(n0, n1) / (l0 * l1) < 0.2 {
                    ok = false;
                    break;
                }
                let _ = other;
            }
            if !ok {
                break;
            }
        }
        if !ok {
            continue;
        }
        // collapse b into a
        for &fi in &shared {
            alive[fi as usize] = false;
        }
        let bf = std::mem::take(&mut vf[b]);
        for fi in bf {
            if !alive[fi as usize] {
                continue;
            }
            for w in f[fi as usize].iter_mut() {
                if *w as usize == b {
                    *w = a as u32;
                }
            }
            vf[a].push(fi);
        }
        vf[a].retain(|&fi| alive[fi as usize]);
        p[a] = newp;
        let qb = q[b];
        q[a].add(&qb);
        inc_area[a] += inc_area[b];
        ver[a] += 1;
        ver[b] += 1;
        collapses += 1;
        for w in neighbors(a, &f, &alive, &vf) {
            push_edge(a, w as usize, &mut heap, &p, &q, &inc_area, &ver);
        }
    }
    // compact
    let mut remap = vec![u32::MAX; nv];
    let mut out_p: Vec<f32> = Vec::new();
    let mut out_i: Vec<u32> = Vec::new();
    for (i, t) in f.iter().enumerate() {
        if !alive[i] {
            continue;
        }
        for &v in t {
            if remap[v as usize] == u32::MAX {
                remap[v as usize] = (out_p.len() / 3) as u32;
                out_p.extend_from_slice(&[p[v as usize][0] as f32, p[v as usize][1] as f32, p[v as usize][2] as f32]);
            }
            out_i.push(remap[v as usize]);
        }
    }
    *positions = out_p;
    *indices = out_i;
    collapses
}

/// Merge vertices closer than `eps` (marching tetrahedra creates one vertex per
/// crossed lattice edge, so an iso level that passes exactly through a lattice
/// node yields several coincident vertices) and drop triangles that collapse.
/// Required before smoothing/decimation, which work on mesh topology.
pub fn weld_vertices(positions: &mut Vec<f32>, indices: &mut Vec<u32>, eps: f32) {
    let nv = positions.len() / 3;
    let inv = 1.0 / eps.max(1e-9);
    let mut map: std::collections::HashMap<[i64; 3], u32> = std::collections::HashMap::with_capacity(nv);
    let mut remap = vec![0u32; nv];
    let mut out: Vec<f32> = Vec::with_capacity(positions.len());
    for v in 0..nv {
        let key = [(positions[3 * v] * inv).round() as i64, (positions[3 * v + 1] * inv).round() as i64, (positions[3 * v + 2] * inv).round() as i64];
        remap[v] = *map.entry(key).or_insert_with(|| {
            out.extend_from_slice(&positions[3 * v..3 * v + 3]);
            (out.len() / 3 - 1) as u32
        });
    }
    let mut idx: Vec<u32> = Vec::with_capacity(indices.len());
    for t in indices.chunks_exact(3) {
        let (a, b, c) = (remap[t[0] as usize], remap[t[1] as usize], remap[t[2] as usize]);
        if a != b && b != c && a != c {
            idx.extend_from_slice(&[a, b, c]);
        }
    }
    *positions = out;
    *indices = idx;
}
