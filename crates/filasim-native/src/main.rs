// SPDX-License-Identifier: AGPL-3.0-only
//! `filasim-native` — runs a smartMaterialGenerator optimization job headless on all CPU cores.
//!
//! ```text
//! filasim-native info <model.stl|3mf>          # bbox, triangles, faces
//! filasim-native run  <job.json> [--out DIR]   # optimize, write results
//! ```
//!
//! Same engine as the browser build, minus the browser: no WASM memory limit,
//! all cores (set `RAYON_NUM_THREADS` to limit), a plain JSON job in and
//! plain files out (summary.json, one STL per region, shape.stl for solid mode).
//!
//! Job file (all lengths mm, forces N, pressures MPa, moments N·mm):
//! ```json
//! { "model": "part.stl",
//!   "material": { "e0": 2000, "nu": 0.35, "density": 1.2, "strength": 40, "strengthZ": 28 },
//!   "voxelSizeMm": 0.9,                       // or "targetCells": 300000
//!   "bcs": [
//!     { "kind": "fixed", "select": { "box": [[x0,y0,z0],[x1,y1,z1]], "normal": [0,0,-1], "tolDeg": 25 } },
//!     { "kind": "force", "select": {...}, "force": [0,0,-50] } ],
//!   "optimize": { "solid": true, "budgetPct": 30, ... }   // OptimizeOpts, see filasim-wasm
//! }
//! ```
//! Selections pick the triangles of the working mesh whose centre lies in `box`
//! and (optionally) whose normal is within `tolDeg` of `normal`; `patches` picks
//! by face id as `info` lists them; `faces` picks by face NAME (needs `faceMap`).
//!
//! Optional keys:
//! - `"faceMap": "faces.json"` — `{ "names": ["A1", ...], "triangleFaces": [0, 0, 3, ...] }`,
//!   one entry per triangle of the (binary) STL, in file order: the CAD face each
//!   triangle belongs to. The faces then become the patches, and `select.faces`
//!   can name them (e.g. the persistent face names of the CAD model).
//! - `"compositeSkin": true` — walls and top/bottom shells thinner than a cell
//!   count with their true share instead of whole cells (infill modes only).
//! - `"solidRods": [{ "base": [x,y,z], "axis": [x,y,z], "radius": r, "height": h }]` — cylinders
//!   printed solid whatever the infill, e.g. the material clamped by a screw (infill modes only).
//! - `"solidBody": "kept.stl"` — material inside this closed body stays in solid mode; with
//!   `"optimize": {"budgetOfPart": true}` the budget counts it in.
//! - `"mode": "check"` — no optimization: solve the model as given and report
//!   displacement, compliance, per-load stiffness and support reactions
//!   (re-checking a finished, trimmed part against the job's loads).
//! - BC kinds besides the basic ones: `cylindrical` (`radial`/`tangential`/`axial`
//!   booleans, default true/false/true) and `mass` (`massKg`, `cgMm` [x,y,z],
//!   `rigid`, loads only under `accelMmS2`).
//! - BC kind `press_only` (`stiffnessNPerMm3`, default 100): a wall that pushes but never pulls and does not hold
//!   sideways. Check mode only; `pressing` in the result is the share of it that carries.
//! - `"surface": true` — check mode writes `surface.bin` (positions, 9 f32 per triangle) and per case
//!   `surface_<number>.bin` (displacement x, y, z in mm and safety factor, 4 f32 per corner; NaN = not judged).
//! - `"buckling": n` — check mode adds `buckling` to every case: the `n` smallest factors on its loads at which the part
//!   gives way sideways (linear, elastic), with the place that moves most. `buckling_<number>.f32` says where material
//!   helps: a point per cell at the surface, each with place, area in mm², mean outward normal and elastic energy per
//!   volume (the whole part stores 1/2), first of the part under its loads and then of every shape; 8 + `factors` f32.
//! - `"cellForces": true` — check mode writes `cells.u32` (number of every filled cell) and per case
//!   `cell_forces_<number>.f32` (force x, y, z at its eight corners, 24 f32 per filled cell); `cellForces` in the result
//!   holds the grid. Summed along the corners both sides of a plane share they give the section force there.
//! - `"loadCases": [{ "name": "LF1", "weight": 1, "bcs": [...], "accelMmS2": [0,0,0] }]` —
//!   loads that act at DIFFERENT times. The top-level `bcs` (usually the supports)
//!   and `accelMmS2` apply to every case. The optimizer weighs the cases against
//!   each other instead of adding their loads up; check mode solves each case on
//!   its own and reports them under `cases`.
//! - `"verifyCases": [...]` — same form as `loadCases`. After an infill
//!   optimization the printable (binned) design is solved under each of them and
//!   reported under `cases` with its safety factor. Default: the load cases.
//!
//! - `"secondVoxelSizeMm": h` — solves the same printable design once more with
//!   cells of this size and reports it under `secondGrid`: what differs between
//!   the two is not a property of the part (infill modes only).
//!
//! Every reported case carries `safety`: the lowest safety factor of the part
//! (`sf`, capped at 10), where it is, the lowest one with the stress averaged
//! over a fixed length (`sfLocal`, does not follow the cell size at sharp edges), and how much of it is mesh noise.

use filasim_wasm::{take_last_error, Model, OptSink};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}

/// Unwrap a wasm-style Result: the native build keeps the message in a thread-local.
fn ok<T>(r: Result<T, wasm_bindgen::JsValue>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(_) => fail(format!("{what}: {}", take_last_error())),
    }
}

struct Stderr {
    t0: Instant,
    quiet: bool,
}

impl OptSink for Stderr {
    fn phase(&self, json: &str) {
        let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
        eprintln!("[{:7.1}s] phase: {}", self.t0.elapsed().as_secs_f64(), v["phase"].as_str().unwrap_or("?"));
    }
    fn iter(&self, json: &str, _: &[f32], _: &[f32], _: &[u32], _: &[f32]) {
        if self.quiet {
            return;
        }
        let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
        eprintln!(
            "[{:7.1}s] iter {:>3}/{} pass {}/{}  compliance {:.4}  mass {:.3}  change {:.4}  cg {} res {}",
            self.t0.elapsed().as_secs_f64(),
            v["iteration"], v["maxIter"], v["pass"], v["passes"],
            v["compliance"].as_f64().unwrap_or(f64::NAN),
            v["massFrac"].as_f64().unwrap_or(f64::NAN),
            v["meanChange"].as_f64().unwrap_or(f64::NAN),
            v["innerIters"], v["innerRes"],
        );
    }
}

fn read_model(path: &Path) -> Model {
    let bytes = std::fs::read(path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    ok(Model::new(&bytes, &path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()), "load model")
}

/// Raw triangles of a BINARY STL in file order (9 floats each), no filtering.
fn read_binary_stl_raw(path: &Path) -> Vec<[f32; 9]> {
    let data = std::fs::read(path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    if data.len() < 84 {
        fail(format!("{}: too short for a binary STL", path.display()));
    }
    let n = u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize;
    if data.len() != 84 + 50 * n {
        fail(format!("{}: `faceMap` needs a binary STL (size does not match {n} triangles)", path.display()));
    }
    (0..n)
        .map(|i| {
            let base = 84 + 50 * i + 12;
            let mut t = [0f32; 9];
            for (k, v) in t.iter_mut().enumerate() {
                let o = base + 4 * k;
                *v = f32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
            }
            t
        })
        .collect()
}

/// Same rule as the STL importer: drop non-finite and exactly degenerate triangles.
fn keep_triangle(t: &[f32; 9]) -> bool {
    if t.iter().any(|x| !x.is_finite()) {
        return false;
    }
    let e1 = [t[3] - t[0], t[4] - t[1], t[5] - t[2]];
    let e2 = [t[6] - t[0], t[7] - t[1], t[8] - t[2]];
    let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
    n != [0.0, 0.0, 0.0]
}

/// Load the job's model. With a `faceMap` the STL is read in file order, every
/// triangle tagged with its CAD face, and the faces become the model's patches.
/// Returns the face names (empty without a face map).
fn load_model(model_path: &Path, face_map: Option<&Path>) -> (Model, Vec<String>) {
    let Some(fm) = face_map else {
        return (read_model(model_path), Vec::new());
    };
    let map: Value = serde_json::from_str(&std::fs::read_to_string(fm).unwrap_or_else(|e| fail(format!("{}: {e}", fm.display()))))
        .unwrap_or_else(|e| fail(format!("faceMap: {e}")));
    let names: Vec<String> = map["names"]
        .as_array()
        .unwrap_or_else(|| fail("faceMap needs `names`"))
        .iter()
        .map(|v| v.as_str().unwrap_or_else(|| fail("faceMap.names: strings expected")).to_string())
        .collect();
    let faces: Vec<u32> = map["triangleFaces"]
        .as_array()
        .unwrap_or_else(|| fail("faceMap needs `triangleFaces`"))
        .iter()
        .map(|v| v.as_u64().unwrap_or_else(|| fail("faceMap.triangleFaces: integers expected")) as u32)
        .collect();
    let raw = read_binary_stl_raw(model_path);
    if raw.len() != faces.len() {
        fail(format!("faceMap: {} entries for {} triangles", faces.len(), raw.len()));
    }
    if let Some(&bad) = faces.iter().find(|&&f| f as usize >= names.len()) {
        fail(format!("faceMap: face index {bad} but only {} names", names.len()));
    }
    let mut pos = Vec::with_capacity(raw.len() * 9);
    let mut fot = Vec::with_capacity(raw.len());
    for (t, &f) in raw.iter().zip(&faces) {
        if keep_triangle(t) {
            pos.extend_from_slice(t);
            fot.push(f);
        }
    }
    let idx: Vec<u32> = (0..(pos.len() / 3) as u32).collect();
    let name = model_path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    (ok(Model::from_mesh(&pos, &idx, &fot, &[], &name), "load model"), names)
}

fn v3(v: &Value, what: &str) -> [f64; 3] {
    let a = v.as_array().filter(|a| a.len() == 3).unwrap_or_else(|| fail(format!("{what}: expected [x,y,z]")));
    [a[0].as_f64().unwrap_or(f64::NAN), a[1].as_f64().unwrap_or(f64::NAN), a[2].as_f64().unwrap_or(f64::NAN)]
}

/// Triangles selected by a job `select` object.
fn select_tris(model: &Model, sel: &Value, face_names: &[String]) -> Vec<u32> {
    let pos = model.positions();
    let n = pos.len() / 9;
    let patches = model.patch_ids();
    let mut want: Option<Vec<u32>> = sel["patches"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|x| x as u32)).collect());
    if let Some(names) = sel["faces"].as_array() {
        if face_names.is_empty() {
            fail("select.faces needs a `faceMap` in the job");
        }
        let ids = names.iter().map(|n| {
            let n = n.as_str().unwrap_or_else(|| fail("select.faces: strings expected"));
            face_names.iter().position(|x| x == n).unwrap_or_else(|| fail(format!("select.faces: unknown face \"{n}\""))) as u32
        });
        want = Some(want.unwrap_or_default().into_iter().chain(ids).collect());
    }
    let bx = sel.get("box").map(|b| (v3(&b[0], "box[0]"), v3(&b[1], "box[1]")));
    let nrm = sel.get("normal").map(|v| v3(v, "normal"));
    let cos_tol = sel["tolDeg"].as_f64().unwrap_or(25.0).to_radians().cos();
    if want.is_none() && bx.is_none() {
        fail("select needs `faces`, `patches` and/or `box`");
    }
    let mut out = Vec::new();
    for t in 0..n {
        let o = 9 * t;
        let p = |i: usize| [pos[o + 3 * i] as f64, pos[o + 3 * i + 1] as f64, pos[o + 3 * i + 2] as f64];
        let (a, b, c) = (p(0), p(1), p(2));
        if let Some(w) = &want {
            if !w.contains(&patches[t]) {
                continue;
            }
        }
        if let Some((lo, hi)) = bx {
            let g = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0];
            if (0..3).any(|d| g[d] < lo[d] || g[d] > hi[d]) {
                continue;
            }
        }
        if let Some(d) = nrm {
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let nn = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
            let l = (nn[0] * nn[0] + nn[1] * nn[1] + nn[2] * nn[2]).sqrt();
            let dl = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if l == 0.0 || (nn[0] * d[0] + nn[1] * d[1] + nn[2] * d[2]) / (l * dl) < cos_tol {
                continue;
            }
        }
        out.push(t as u32);
    }
    out
}

fn info(path: &Path) {
    let m = read_model(path);
    let b = m.bbox();
    let pos = m.positions();
    let patches = m.patch_ids();
    let mut area = std::collections::BTreeMap::<u32, (f64, [f64; 3])>::new();
    for t in 0..pos.len() / 9 {
        let o = 9 * t;
        let p = |i: usize| [pos[o + 3 * i] as f64, pos[o + 3 * i + 1] as f64, pos[o + 3 * i + 2] as f64];
        let (a, bb, c) = (p(0), p(1), p(2));
        let u = [bb[0] - a[0], bb[1] - a[1], bb[2] - a[2]];
        let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
        let e = area.entry(patches[t]).or_insert((0.0, [0.0; 3]));
        e.0 += 0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        for d in 0..3 {
            e.1[d] += 0.5 * n[d];
        }
    }
    let mut faces: Vec<_> = area.into_iter().collect();
    faces.sort_by(|a, b| b.1 .0.partial_cmp(&a.1 .0).unwrap());
    let faces: Vec<Value> = faces
        .iter()
        .take(40)
        .map(|(id, (a, n))| {
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
            let nn = [n[0] / l, n[1] / l, n[2] / l].map(|x| (x * 1000.0).round() / 1000.0);
            json!({"id": id, "areaMm2": (a * 100.0).round() / 100.0, "normal": nn})
        })
        .collect();
    println!("{}", serde_json::to_string_pretty(&json!({
        "triangles": m.triangle_count(), "bbox": b, "faces": m.patch_count(), "largestFaces": faces,
        "threads": filasim_core::par::num_threads(),
    })).unwrap());
}

/// (closed 2-manifold?, enclosed volume mm³) of a triangle mesh.
fn mesh_stats(pos: &[f32], idx: &[u32]) -> (bool, f64) {
    let mut edges: std::collections::HashMap<(u32, u32), (u32, i32)> = std::collections::HashMap::new();
    let mut vol = 0f64;
    for t in idx.chunks_exact(3) {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let e = edges.entry((a.min(b), a.max(b))).or_insert((0, 0));
            e.0 += 1;
            e.1 += if a < b { 1 } else { -1 };
        }
        let p = |i: u32| [pos[3 * i as usize] as f64, pos[3 * i as usize + 1] as f64, pos[3 * i as usize + 2] as f64];
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        vol += (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0;
    }
    // closed & consistently oriented: every edge in exactly two faces, opposite directions
    (edges.values().all(|&(n, o)| n == 2 && o == 0), vol)
}

fn write_stl(path: &Path, pos: &[f32], idx: &[u32]) {
    let mut out = vec![0u8; 80];
    out.extend_from_slice(&((idx.len() / 3) as u32).to_le_bytes());
    for t in idx.chunks_exact(3) {
        let v = |i: u32| [pos[3 * i as usize], pos[3 * i as usize + 1], pos[3 * i as usize + 2]];
        let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let mut n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l > 0.0 {
            n = [n[0] / l, n[1] / l, n[2] / l];
        }
        for f in n.iter().chain(a.iter()).chain(b.iter()).chain(c.iter()) {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    std::fs::write(path, out).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
}

/// Little-endian f32 values without a header.
fn write_floats(path: &Path, values: &[f32]) {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(path, bytes).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
}

/// Loads and supports that act together.
struct Case {
    name: String,
    weight: f64,
    accel: [f64; 3],
    bcs: Vec<Value>,
}

/// The job's load cases under `key`; a job without them is one case.
fn load_cases(job: &Value, key: &str) -> Vec<Case> {
    let common = job["bcs"].as_array().unwrap_or_else(|| fail("job needs `bcs`"));
    let accel = |v: &Value| v.get("accelMmS2").map(|a| v3(a, "accelMmS2"));
    let base = accel(job).unwrap_or([0.0; 3]);
    let Some(list) = job.get(key) else {
        return vec![Case { name: String::new(), weight: 1.0, accel: base, bcs: common.clone() }];
    };
    let list = list.as_array().filter(|l| !l.is_empty()).unwrap_or_else(|| fail(format!("{key}: a non-empty list expected")));
    list.iter()
        .enumerate()
        .map(|(i, c)| {
            let own = c["bcs"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            let weight = c.get("weight").map_or(1.0, |w| w.as_f64().filter(|w| *w > 0.0).unwrap_or_else(|| fail(format!("{key}[{i}]: weight must be > 0"))));
            Case {
                name: c["name"].as_str().map_or_else(|| format!("case{}", i + 1), String::from),
                weight,
                accel: accel(c).unwrap_or(base),
                bcs: common.iter().chain(own).cloned().collect(),
            }
        })
        .collect()
}

/// Make `case` the model's live setup.
fn apply_case(model: &mut Model, case: &Case, face_names: &[String]) {
    model.set_accel(case.accel[0], case.accel[1], case.accel[2]);
    model.clear_bcs();
    for (i, bc) in case.bcs.iter().enumerate() {
        let kind = bc["kind"].as_str().unwrap_or("");
        let tris = select_tris(model, &bc["select"], face_names);
        if tris.is_empty() && kind != "accel" {
            fail(format!("bcs[{i}] ({kind}): the selection matches no triangle"));
        }
        let vec = |k: &str| v3(&bc[k], k);
        match kind {
            "fixed" => model.add_fixed(&tris),
            "frictionless" => model.add_frictionless(&tris),
            "displacement" => {
                let a = bc["axes"].as_array().map(|a| a.iter().map(|x| x.as_bool().unwrap_or(false)).collect::<Vec<_>>()).unwrap_or(vec![false, false, true]);
                let d = if bc.get("disp").is_some() { vec("disp") } else { [0.0; 3] };
                model.add_displacement(&tris, a[0], a[1], a[2], d[0], d[1], d[2]);
            }
            "press_only" => model.add_press_only(&tris, bc["stiffnessNPerMm3"].as_f64().unwrap_or(100.0)),
            "elastic" => model.add_elastic(&tris, bc["stiffnessNPerMm3"].as_f64().unwrap_or(100.0)),
            "force" => {
                let f = vec("force");
                model.add_force(&tris, f[0], f[1], f[2]);
            }
            "pressure" => model.add_pressure(&tris, bc["pressureMpa"].as_f64().unwrap_or_else(|| fail("pressure needs pressureMpa"))),
            "bearing" => {
                let f = vec("force");
                model.add_bearing(&tris, f[0], f[1], f[2]);
            }
            "moment" => {
                let mm = vec("momentNmm");
                model.add_moment(&tris, mm[0], mm[1], mm[2]);
            }
            "cylindrical" => {
                let b = |k: &str, d: bool| bc[k].as_bool().unwrap_or(d);
                model.add_cylindrical(&tris, b("radial", true), b("tangential", false), b("axial", true));
            }
            "mass" => {
                let kg = bc["massKg"].as_f64().unwrap_or_else(|| fail(format!("bcs[{i}]: mass needs massKg")));
                let cg = vec("cgMm");
                // The engine takes tonnes (mm–N–t system).
                model.add_mass(&tris, cg[0], cg[1], cg[2], kg * 1e-3, bc["rigid"].as_bool().unwrap_or(false));
            }
            other => fail(format!("bcs[{i}]: unsupported kind \"{other}\"")),
        }
        eprintln!("{} bc {i}: {kind} on {} triangles", case.name, tris.len());
    }
}

/// Material, grid and load cases of the job on a fresh model; `cells` overrides the job's resolution.
fn prepare(model: &mut Model, base: &Path, job: &Value, cases: &[Case], face_names: &[String], cells: Option<u64>) {
    let m = &job["material"];
    let num = |k: &str, d: f64| m[k].as_f64().unwrap_or(d);
    model.set_material(num("e0", 2000.0), num("nu", 0.35), num("density", 1.2), num("strength", 40.0), num("strengthZ", 28.0), m["shearStrengthZ"].as_f64());
    if let Some(c) = cells {
        model.set_resolution(c as u32);
    } else if let Some(h) = job["voxelSizeMm"].as_f64() {
        model.set_voxel_size(h);
    } else if let Some(c) = job["targetCells"].as_u64() {
        model.set_resolution(c as u32);
    }
    model.set_composite_skin(job["compositeSkin"].as_bool().unwrap_or(false));
    let rods: Vec<f64> = job["solidRods"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|r| {
            let numbers = |k: &str| r[k].as_array().into_iter().flatten().map(|x| x.as_f64().unwrap_or(0.0)).collect::<Vec<_>>();
            [numbers("base"), numbers("axis"), vec![r["radius"].as_f64().unwrap_or(0.0), r["height"].as_f64().unwrap_or(0.0)]].concat()
        })
        .collect();
    ok(model.set_solid_rods(&rods), "solidRods");
    if let Some(body) = job["solidBody"].as_str() {
        let path = base.join(body);
        let data = std::fs::read(&path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
        ok(model.set_solid_body(&data), "solidBody");
    }
    model.set_exact_boundary(job["exactBoundary"].as_bool().unwrap_or(false));
    model.clear_load_cases();
    for c in cases {
        apply_case(model, c, face_names);
        if cases.len() > 1 {
            model.add_load_case(c.weight);
        }
    }
    if cases.len() > 1 {
        // The optimizer verifies the design against the live setup: the first case.
        apply_case(model, &cases[0], face_names);
    }
}

fn run(job_path: &Path, out_dir: &Path, quiet: bool) {
    let job: Value = serde_json::from_str(&std::fs::read_to_string(job_path).unwrap_or_else(|e| fail(format!("{}: {e}", job_path.display()))))
        .unwrap_or_else(|e| fail(format!("job file: {e}")));
    std::fs::create_dir_all(out_dir).unwrap_or_else(|e| fail(format!("{}: {e}", out_dir.display())));
    let base = job_path.parent().unwrap_or(Path::new("."));
    let model_path = base.join(job["model"].as_str().unwrap_or_else(|| fail("job needs `model`")));
    let face_map = job["faceMap"].as_str().map(|f| base.join(f));
    let t0 = Instant::now();
    let (mut model, face_names) = load_model(&model_path, face_map.as_deref());
    let cases = load_cases(&job, "loadCases");
    prepare(&mut model, base, &job, &cases, &face_names, None);
    std::fs::write(out_dir.join("job.json"), serde_json::to_string_pretty(&job).unwrap()).unwrap();
    if job["mode"].as_str() == Some("check") {
        check_run(&mut model, &model_path, &job, &cases, &face_names, out_dir, t0);
        return;
    }
    let opts = job.get("optimize").cloned().unwrap_or(json!({}));
    let sink = Stderr { t0: Instant::now(), quiet };
    eprintln!("threads: {}", filasim_core::par::num_threads());
    let vox: Value = serde_json::from_str(&ok(model.voxel_info(), "voxelize")).unwrap_or(Value::Null);
    eprintln!("grid: {vox}");
    let t_opt = Instant::now();
    // Coarse to fine: the layout forms on few cells, the fine grid only refines it.
    if let Some(cells) = job["coarseCells"].as_u64() {
        let (mut coarse, _) = load_model(&model_path, face_map.as_deref());
        prepare(&mut coarse, base, &job, &cases, &face_names, Some(cells));
        ok(coarse.optimize_with(&opts.to_string(), &sink), "optimize coarse");
        eprintln!("coarse start: {} cells filled", model.warm_start_from(&coarse));
    }
    let summary = ok(model.optimize_with(&opts.to_string(), &sink), "optimize");
    let secs = t_opt.elapsed().as_secs_f64();
    let mut sm: Value = serde_json::from_str(&summary).unwrap_or(Value::Null);
    sm["wallSeconds"] = json!(secs);
    sm["threads"] = json!(filasim_core::par::num_threads());
    sm["setupSeconds"] = json!(t0.elapsed().as_secs_f64() - secs);
    sm["driver"] = driver_info();
    // Before the cases are verified: setting their loads drops the design and its regions with it
    for i in 0..model.region_count() {
        let name = format!("region{}_density{:.0}.stl", i, model.region_density(i) * 100.0);
        write_stl(&out_dir.join(name), &model.region_positions(i), &model.region_indices(i));
    }
    if !opts["solid"].as_bool().unwrap_or(false) {
        let verify = if job.get("verifyCases").is_some() { load_cases(&job, "verifyCases") } else { cases };
        // Setting the loads of a case drops the design, so the other grid takes it over first
        model.keep_design_mass();
        let second = job["secondVoxelSizeMm"].as_f64().filter(|h| *h > 0.0).map(|h| {
            let (mut second, _) = load_model(&model_path, face_map.as_deref());
            let mut again = job.clone();
            again["voxelSizeMm"] = json!(h);
            prepare(&mut second, base, &again, &verify[..1], &face_names, None);
            ok(second.take_design(&model), "second grid");
            (h, second)
        });
        sm["cases"] = verify.iter().map(|c| verify_case(&mut model, c, &face_names)).collect();
        if let Some((h, mut second)) = second {
            let cases: Value = verify.iter().map(|c| verify_case(&mut second, c, &face_names)).collect();
            sm["secondGrid"] = json!({ "voxelSizeMm": h, "cases": cases });
        }
    }
    std::fs::write(out_dir.join("summary.json"), serde_json::to_string_pretty(&sm).unwrap()).unwrap();
    if opts["solid"].as_bool().unwrap_or(false) {
        if let Ok(b) = model.export_solid_stl() {
            std::fs::write(out_dir.join("shape.stl"), b).unwrap();
        } else {
            eprintln!("note: no shape.stl ({})", take_last_error());
        }
    }
    if let Some(name) = job["export"]["field"].as_str() {
        let (n, h, corner, field) = ok(model.density_field(), "density field");
        let data: Vec<u8> = field.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(out_dir.join(name), data).unwrap_or_else(|e| fail(format!("{name}: {e}")));
        sm["field"] = json!({ "file": name, "cells": n, "h": h, "corner": corner });
        std::fs::write(out_dir.join("summary.json"), serde_json::to_string_pretty(&sm).unwrap()).unwrap();
    }
    if let Some(ex) = job.get("export").filter(|ex| ex["formats"].as_array().is_none_or(|f| !f.is_empty())) {
        let t_ex = Instant::now();
        let thr = ex["threshold"].as_f64().unwrap_or(0.5);
        let refine = ex["refine"].as_u64().unwrap_or(2) as usize;
        let smooth = ex["smoothPasses"].as_u64().unwrap_or(4) as usize;
        let tol = ex["toleranceMm"].as_f64().unwrap_or(0.02);
        // Without a cap the decimator turns flat faces into a few huge slivers.
        let h = vox["h"].as_f64().unwrap_or(1.0);
        let max_edge = ex["maxEdgeMm"].as_f64().unwrap_or(4.0 * h);
        let (pos, idx, before) = ok(model.fine_surface(thr, refine, smooth, tol, max_edge), "fine surface");
        let stats = mesh_stats(&pos, &idx);
        let formats: Vec<&str> = ex["formats"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or(vec!["stl", "step"]);
        let mut files = Vec::new();
        if formats.contains(&"stl") {
            write_stl(&out_dir.join("shape_fine.stl"), &pos, &idx);
            files.push("shape_fine.stl");
        }
        if formats.contains(&"step") {
            let step = filasim_core::stepout::write_faceted_step(&pos, &idx, "filasim_shape");
            std::fs::write(out_dir.join("shape.step"), step).unwrap();
            files.push("shape.step");
        }
        sm["fineMesh"] = json!({
            "refine": refine, "smoothPasses": smooth, "toleranceMm": tol, "maxEdgeMm": max_edge, "isoThreshold": thr,
            "trianglesBeforeDecimation": before, "triangles": idx.len() / 3, "vertices": pos.len() / 3,
            "closedManifold": stats.0, "volumeMm3": stats.1, "files": files,
            "seconds": t_ex.elapsed().as_secs_f64(),
        });
        std::fs::write(out_dir.join("summary.json"), serde_json::to_string_pretty(&sm).unwrap()).unwrap();
    }
    println!("{}", serde_json::to_string_pretty(&sm).unwrap());
    eprintln!("done in {:.1}s (optimize {:.1}s) → {}", t0.elapsed().as_secs_f64(), secs, out_dir.display());
}

fn driver_info() -> Value {
    json!({ "name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION") })
}

/// `"mode": "check"`: solve the part as given (no optimization) and report what
/// a reviewer needs to compare it with the optimizer's own numbers.
fn check_run(model: &mut Model, model_path: &Path, job: &Value, cases: &[Case], face_names: &[String], out_dir: &Path, t0: Instant) {
    let vox: Value = serde_json::from_str(&ok(model.voxel_info(), "voxelize")).unwrap_or(Value::Null);
    eprintln!("grid: {vox}");
    // Mesh volume and mass of the part as delivered (not of the voxel grid).
    let (closed, vol) = mesh_stats_soup(&model.original_positions());
    let density = job["material"]["density"].as_f64().unwrap_or(1.2);
    let mut results: Vec<Value> = Vec::new();
    let mut grid = Value::Null;
    let surface = job["surface"] == true;
    if surface {
        write_floats(&out_dir.join("surface.bin"), &model.positions());
    }
    for (i, c) in cases.iter().enumerate() {
        apply_case(model, c, face_names);
        results.push(check_case(model, c, out_dir));
        if surface {
            write_floats(&out_dir.join(format!("surface_{i}.bin")), &ok(model.surface_result(), "surface"));
        }
        if let Some(count) = job["buckling"].as_u64().filter(|n| *n > 0) {
            let found: Value =
                serde_json::from_str(&ok(model.buckling(count as usize), "buckling")).unwrap_or(Value::Null);
            results[i]["buckling"] = found;
            write_floats(&out_dir.join(format!("buckling_{i}.f32")), &model.buckling_samples());
        }
        if job["cellForces"] == true {
            // Number of each filled cell, then the forces at its eight corners per case: what section forces follow from
            let (n, h, corner, cells) = ok(model.cell_forces(), "cell forces");
            let forces: Vec<f32> = cells.iter().flat_map(|(_, f)| *f).collect();
            write_floats(&out_dir.join(format!("cell_forces_{i}.f32")), &forces);
            let numbers: Vec<u8> = cells.iter().flat_map(|(c, _)| (*c as u32).to_le_bytes()).collect();
            std::fs::write(out_dir.join("cells.u32"), numbers).unwrap_or_else(|e| fail(format!("cells.u32: {e}")));
            grid = json!({ "cells": n, "h": h, "corner": corner, "filled": cells.len() });
        }
    }
    // Headline numbers: the case that bends the part most.
    let disp = |v: &Value| v["maxDisplacement"].as_f64().unwrap_or(f64::INFINITY);
    let mut sm = results.iter().max_by(|a, b| disp(a).total_cmp(&disp(b))).cloned().unwrap_or(Value::Null);
    let more = json!({
        "mode": "check",
        "ok": true,
        "model": model_path.file_name().map(|s| s.to_string_lossy().into_owned()),
        "grid": vox,
        "meshClosed": closed,
        "volumeMm3": vol,
        "massGrams": vol * density * 1e-3,
        "threads": filasim_core::par::num_threads(),
        "driver": driver_info(),
    });
    for (k, v) in more.as_object().unwrap() {
        sm[k.as_str()] = v.clone();
    }
    if !grid.is_null() {
        sm["cellForces"] = grid;
    }
    if job.get("loadCases").is_some() {
        sm["cases"] = json!(results);
    }
    std::fs::write(out_dir.join("summary.json"), serde_json::to_string_pretty(&sm).unwrap()).unwrap();
    println!("{}", serde_json::to_string_pretty(&sm).unwrap());
    eprintln!("check done in {:.1}s → {}", t0.elapsed().as_secs_f64(), out_dir.display());
}

/// Loose pieces without load or support are left out of a check up to this share of the solid cells.
const IDLE_SHARE: f64 = 0.01;

/// Solve the live setup and report it.
fn check_case(model: &mut Model, case: &Case, out_dir: &Path) -> Value {
    let mut report: Value = serde_json::from_str(&ok(model.check(), "check")).unwrap_or(Value::Null);
    if report["ok"] != true && ok(model.drop_idle_islands(IDLE_SHARE), "islands") > 0 {
        eprintln!("{}: loose shreds without load or support left out", case.name);
        report = serde_json::from_str(&ok(model.check(), "check")).unwrap_or(Value::Null);
    }
    if report["ok"].as_bool() != Some(true) {
        std::fs::write(out_dir.join("summary.json"), serde_json::to_string_pretty(&json!({"mode": "check", "ok": false, "case": case.name, "check": report})).unwrap()).unwrap();
        fail(format!("{} model is under-constrained or has floating islands: {report}", case.name));
    }
    let t_solve = Instant::now();
    let sol: Value = serde_json::from_str(&ok(model.solve(), "solve")).unwrap_or(Value::Null);
    let secs = t_solve.elapsed().as_secs_f64();
    let stiff: Value = serde_json::from_str(&ok(model.load_stiffness(), "load stiffness")).unwrap_or(Value::Null);
    let reactions: Value = serde_json::from_str(&ok(model.reaction_forces(), "reactions")).unwrap_or(Value::Null);
    let mut v = json!({
        "iterations": sol["iterations"],
        "converged": sol["converged"],
        "pressing": sol["pressing"],
        "rounds": sol["rounds"],
        "relResidual": sol["relResidual"],
        "maxDisplacement": sol["maxDisplacement"],
        "maxSurfaceDisplacement": ok(model.max_surface_displacement(), "displacement"),
        "complianceNmm": stiff["complianceNmm"],
        "loads": stiff["loads"],
        "reactions": reactions,
        "safety": safety(model),
        "solveSeconds": secs,
    });
    if !case.name.is_empty() {
        v["case"] = json!(case.name);
    }
    v
}

/// Solve the optimized design under one load case.
fn verify_case(model: &mut Model, case: &Case, face_names: &[String]) -> Value {
    apply_case(model, case, face_names);
    let sol: Value = serde_json::from_str(&ok(model.solve_optimized(), "verify")).unwrap_or(Value::Null);
    json!({ "case": case.name, "converged": sol["converged"], "maxDisplacement": sol["maxDisplacement"], "safety": safety(model) })
}

/// Lowest safety factor of the live solution against material and layer strength.
fn safety(model: &Model) -> Value {
    serde_json::from_str(&ok(model.criterion_sf("both"), "safety factor")).unwrap_or(Value::Null)
}

/// (closed?, volume mm³) of a triangle soup (9 floats per triangle): welds
/// vertices by exact position first, then runs [`mesh_stats`].
fn mesh_stats_soup(pos: &[f32]) -> (bool, f64) {
    let mut ids: std::collections::HashMap<[u32; 3], u32> = std::collections::HashMap::new();
    let mut verts: Vec<f32> = Vec::new();
    let mut idx = Vec::with_capacity(pos.len() / 3);
    for v in pos.chunks_exact(3) {
        let key = [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()];
        let id = *ids.entry(key).or_insert_with(|| {
            verts.extend_from_slice(v);
            (verts.len() / 3 - 1) as u32
        });
        idx.push(id);
    }
    mesh_stats(&verts, &idx)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(|s| s.as_str()) {
        Some("info") if a.len() == 2 => info(Path::new(&a[1])),
        Some("run") if a.len() >= 2 => {
            let out = a.iter().position(|x| x == "--out").and_then(|i| a.get(i + 1)).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("filasim-out"));
            run(Path::new(&a[1]), &out, a.iter().any(|x| x == "--quiet"));
        }
        _ => {
            eprintln!("usage:\n  filasim-native info <model.stl|3mf>\n  filasim-native run <job.json> [--out DIR] [--quiet]");
            std::process::exit(2);
        }
    }
}
