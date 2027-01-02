// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Stefan Hermann (CNC Kitchen) <stefan@cnckitchen.com>
// Modified since 2026-11-02 for smartMaterialGenerator, see NOTICE.md

//! filasim-core: voxel-based structural analysis engine for filaSim
//! (formerly "Smart Infill Generator" — hence the `sig` crate prefix).
//!
//! Pipeline: triangle mesh (STL) -> winding-number voxelization -> matrix-free
//! hex-element FEA preconditioned by geometric multigrid (MGCG).
//! f32 storage with f64 reductions; designed to run native (rayon) and in WASM
//! (sequential or wasm threads via the `parallel` feature).

pub mod attach;
pub mod bins;
pub mod buckling;
pub mod buildsim;
pub mod bvh;
pub mod cancel;
pub mod check;
pub mod cutcell;
pub mod decimate;
pub mod cylinder;
pub mod deepprobe;
pub mod eps;
pub mod fem;
pub mod freq;
pub mod mesh;
pub mod materials;
pub mod mg;
pub mod mmgen;
pub mod mmopt;
pub mod modal;
pub mod onesided;
pub mod orient;
pub mod par;
pub mod pipeline;
pub mod progress;
pub mod reaction;
pub mod rigid;
pub mod segment;
pub mod selfsupport;
pub mod settings;
pub mod simp;
pub mod solve;
pub mod strength;
pub mod spr;
pub mod stepout;
pub mod stress;
pub mod submodel;
pub mod surfrecover;
pub mod surfshell;
pub mod thingap;
pub mod threemf;
pub mod threshold;
pub mod ti;
pub mod voxel;
pub mod zip;

pub use mesh::TriMesh;
pub use solve::{
    pad_for_levels, solve_nodes, solve_static, BoxRegion, NodeProblem, SolveError, SolveSettings,
    Solution, StaticProblem,
};
pub use voxel::VoxelGrid;
