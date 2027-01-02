// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end checks of the job interface VAD uses (`faceMap`, `select.faces`,
//! `cylindrical`, `mass`, `accelMmS2`, `"mode": "check"`), each against a
//! closed-form beam solution. They run the real `filasim-native` binary.
//!
//! Beam: 100 × 10 × 10 mm along x, E = 2000 MPa, ν = 0.3, h = 1 mm voxels,
//! clamped at x = 0. Reference: Timoshenko cantilever (bending + shear), the
//! same closed form `bench_solve` in filasim-wasm uses. Tolerance ±5 %.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::process::Command;

const E: f64 = 2000.0;
const NU: f64 = 0.3;
const L: f64 = 100.0;
const B: f64 = 10.0;
const H: f64 = 10.0;
const TOL: f64 = 0.05;

fn kappa_rect() -> f64 {
    10.0 * (1.0 + NU) / (12.0 + 11.0 * NU)
}
fn g_mod() -> f64 {
    E / (2.0 * (1.0 + NU))
}

/// Tip deflection of a cantilever under a tip force (bending + shear).
fn tip_force(f: f64, l: f64, i: f64, a: f64, kappa: f64) -> f64 {
    f * l.powi(3) / (3.0 * E * i) + f * l / (kappa * g_mod() * a)
}

struct Tri {
    v: [[f32; 3]; 3],
    face: u32,
}

fn quad(out: &mut Vec<Tri>, a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], face: u32) {
    let f = |p: [f64; 3]| [p[0] as f32, p[1] as f32, p[2] as f32];
    out.push(Tri { v: [f(a), f(b), f(c)], face });
    out.push(Tri { v: [f(a), f(c), f(d)], face });
}

/// Box [0,L]×[0,B]×[0,H], outward normals. Faces: x0 x1 y0 y1 z0 z1.
fn beam() -> (Vec<Tri>, Vec<&'static str>) {
    beam_of(L, B, H)
}

/// [`beam`] with other dimensions.
fn beam_of(l: f64, b: f64, h: f64) -> (Vec<Tri>, Vec<&'static str>) {
    let p = |x: f64, y: f64, z: f64| [x, y, z];
    let mut t = Vec::new();
    quad(&mut t, p(0., 0., 0.), p(0., 0., h), p(0., b, h), p(0., b, 0.), 0); // x0 (-x)
    quad(&mut t, p(l, 0., 0.), p(l, b, 0.), p(l, b, h), p(l, 0., h), 1); // x1 (+x)
    quad(&mut t, p(0., 0., 0.), p(l, 0., 0.), p(l, 0., h), p(0., 0., h), 2); // y0 (-y)
    quad(&mut t, p(0., b, 0.), p(0., b, h), p(l, b, h), p(l, b, 0.), 3); // y1 (+y)
    quad(&mut t, p(0., 0., 0.), p(0., b, 0.), p(l, b, 0.), p(l, 0., 0.), 4); // z0 (-z)
    quad(&mut t, p(0., 0., h), p(l, 0., h), p(l, b, h), p(0., b, h), 5); // z1 (+z)
    (t, vec!["x0", "x1", "y0", "y1", "z0", "z1"])
}

/// Round rod of radius r along x (n-gon), length L. Faces: x0, x1, mantle split
/// at x = clamp into "mantle_clamp" and "mantle_free".
fn rod(r: f64, n: usize, clamp: f64) -> (Vec<Tri>, Vec<&'static str>) {
    let mut t = Vec::new();
    let pt = |x: f64, k: usize| {
        let a = 2.0 * PI * k as f64 / n as f64;
        [x, r * a.cos(), r * a.sin()]
    };
    for k in 0..n {
        let k1 = (k + 1) % n;
        // end caps (fans), outward normals
        let f = |p: [f64; 3]| [p[0] as f32, p[1] as f32, p[2] as f32];
        t.push(Tri { v: [f([0., 0., 0.]), f(pt(0., k1)), f(pt(0., k))], face: 0 });
        t.push(Tri { v: [f([L, 0., 0.]), f(pt(L, k)), f(pt(L, k1))], face: 1 });
        quad(&mut t, pt(0., k), pt(0., k1), pt(clamp, k1), pt(clamp, k), 2);
        quad(&mut t, pt(clamp, k), pt(clamp, k1), pt(L, k1), pt(L, k), 3);
    }
    (t, vec!["x0", "x1", "mantle_clamp", "mantle_free"])
}

fn write_model(dir: &Path, tris: &[Tri], names: &[&str]) {
    let mut out = vec![0u8; 80];
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for t in tris {
        out.extend_from_slice(&[0u8; 12]);
        for v in &t.v {
            for c in v {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    std::fs::write(dir.join("part.stl"), out).unwrap();
    let map = json!({ "names": names, "triangleFaces": tris.iter().map(|t| t.face).collect::<Vec<_>>() });
    std::fs::write(dir.join("faces.json"), map.to_string()).unwrap();
}

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vad_interface_{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Run a check job; returns summary.json.
fn run_check(dir: &Path, extra: Value, voxel: f64, density: f64) -> Value {
    let mut job = json!({
        "model": "part.stl",
        "faceMap": "faces.json",
        "mode": "check",
        "material": { "e0": E, "nu": NU, "density": density, "strength": 40, "strengthZ": 28 },
        "voxelSizeMm": voxel,
    });
    for (k, v) in extra.as_object().unwrap() {
        job[k] = v.clone();
    }
    std::fs::write(dir.join("job.in.json"), job.to_string()).unwrap();
    let out = dir.join("out");
    let st = Command::new(env!("CARGO_BIN_EXE_filasim-native"))
        .arg("run")
        .arg(dir.join("job.in.json"))
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(st.status.success(), "driver failed: {}", String::from_utf8_lossy(&st.stderr));
    serde_json::from_str(&std::fs::read_to_string(out.join("summary.json")).unwrap()).unwrap()
}

fn mean_disp(sum: &Value, load: usize) -> [f64; 3] {
    let m = &sum["loads"][load]["meanDisplacementMm"];
    [m[0].as_f64().unwrap(), m[1].as_f64().unwrap(), m[2].as_f64().unwrap()]
}

fn assert_close(what: &str, got: f64, want: f64) {
    let rel = (got - want) / want;
    eprintln!("{what}: got {got:.6}, closed form {want:.6}, deviation {:+.2} %", rel * 100.0);
    assert!(rel.abs() <= TOL, "{what}: {got} vs {want} ({:+.2} %)", rel * 100.0);
}

fn beam_dir(name: &str) -> PathBuf {
    let d = workdir(name);
    let (t, n) = beam();
    write_model(&d, &t, &n);
    d
}

#[test]
fn tip_force_by_face_name_matches_timoshenko() {
    let d = beam_dir("force");
    let f = -10.0;
    let s = run_check(
        &d,
        json!({ "bcs": [
            { "kind": "fixed", "select": { "faces": ["x0"] } },
            { "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, f] } ] }),
        1.0,
        1.2,
    );
    assert_eq!(s["mode"], "check");
    assert_eq!(s["converged"], true);
    let i = B * H.powi(3) / 12.0;
    assert_close("tip force, mean tip w", mean_disp(&s, 1)[2], tip_force(f, L, i, B * H, kappa_rect()));
    // Delivered-part numbers: closed mesh, volume and mass of the box.
    assert_eq!(s["meshClosed"], true);
    assert!((s["volumeMm3"].as_f64().unwrap() - L * B * H).abs() < 1e-3);
    assert!((s["massGrams"].as_f64().unwrap() - L * B * H * 1.2e-3).abs() < 1e-6);
}

#[test]
fn face_names_select_the_same_triangles_as_boxes() {
    let d = beam_dir("names_vs_box");
    let by_name = run_check(
        &d,
        json!({ "bcs": [
            { "kind": "fixed", "select": { "faces": ["x0"] } },
            { "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, -10] } ] }),
        1.0,
        1.2,
    );
    let by_box = run_check(
        &d,
        json!({ "bcs": [
            { "kind": "fixed", "select": { "box": [[-0.1, -1, -1], [0.1, 11, 11]] } },
            { "kind": "force", "select": { "box": [[99.9, -1, -1], [100.1, 11, 11]] }, "force": [0, 0, -10] } ] }),
        1.0,
        1.2,
    );
    assert_eq!(by_name["maxDisplacement"], by_box["maxDisplacement"]);
    assert_eq!(by_name["complianceNmm"], by_box["complianceNmm"]);
}

#[test]
fn tip_moment_matches_closed_form() {
    let d = beam_dir("moment");
    // Couple about +y on the tip: bends the tip toward -z, w = M·L²/(2EI).
    let m = 1000.0;
    let s = run_check(
        &d,
        json!({ "bcs": [
            { "kind": "fixed", "select": { "faces": ["x0"] } },
            { "kind": "moment", "select": { "faces": ["x1"] }, "momentNmm": [0, m, 0] } ] }),
        1.0,
        1.2,
    );
    let i = B * H.powi(3) / 12.0;
    let w = mean_disp(&s, 1)[2];
    assert_close("tip moment, |mean tip w|", w.abs(), m * L * L / (2.0 * E * i));
}

#[test]
fn end_pressure_matches_axial_closed_form() {
    let d = beam_dir("pressure");
    let p = 1.0;
    let s = run_check(
        &d,
        json!({ "bcs": [
            { "kind": "fixed", "select": { "faces": ["x0"] } },
            { "kind": "pressure", "select": { "faces": ["x1"] }, "pressureMpa": p } ] }),
        1.0,
        1.2,
    );
    let u = mean_disp(&s, 1)[0];
    assert_close("end pressure, |mean tip u|", u.abs(), p * L / E);
}

#[test]
fn self_weight_matches_uniform_load_closed_form() {
    let d = beam_dir("selfweight");
    // 1000 g so the deflection is well above solver noise (linear anyway).
    let (rho_g_cm3, a) = (1.2, 9810.0 * 1000.0);
    let s = run_check(
        &d,
        json!({ "accelMmS2": [0, 0, -a], "bcs": [ { "kind": "fixed", "select": { "faces": ["x0"] } } ] }),
        1.0,
        rho_g_cm3,
    );
    let i = B * H.powi(3) / 12.0;
    let q = rho_g_cm3 * 1e-9 * a * B * H; // N/mm
    let exact = q * L.powi(4) / (8.0 * E * i) + q * L * L / (2.0 * kappa_rect() * g_mod() * B * H);
    assert_close("self weight, max |u|", s["maxDisplacement"].as_f64().unwrap(), exact);
}

#[test]
fn point_mass_at_tip_matches_tip_force() {
    let d = beam_dir("mass");
    // Negligible beam density, so only the point mass loads the beam: F = m·a.
    let (kg, a) = (0.5, 9810.0 * 2.0);
    let s = run_check(
        &d,
        json!({ "accelMmS2": [0, 0, -a], "bcs": [
            { "kind": "fixed", "select": { "faces": ["x0"] } },
            { "kind": "mass", "select": { "faces": ["x1"] }, "massKg": kg, "cgMm": [L, B / 2.0, H / 2.0] } ] }),
        1.0,
        1e-6,
    );
    let f = -kg * 1e-3 * a; // N
    let i = B * H.powi(3) / 12.0;
    assert_close("point mass, mean tip w", mean_disp(&s, 1)[2], tip_force(f, L, i, B * H, kappa_rect()));
}

#[test]
fn cylindrical_clamp_matches_cantilever_of_free_length() {
    let d = workdir("cylindrical");
    let (r, clamp) = (5.0, 10.0);
    let (t, n) = rod(r, 96, clamp);
    write_model(&d, &t, &n);
    let f = -10.0;
    let s = run_check(
        &d,
        json!({ "bcs": [
            { "kind": "cylindrical", "select": { "faces": ["mantle_clamp"] }, "radial": true, "tangential": true, "axial": true },
            { "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, f] } ] }),
        0.5,
        1.2,
    );
    let i = PI * r.powi(4) / 4.0;
    let a = PI * r * r;
    let kappa_circ = 6.0 * (1.0 + NU) / (7.0 + 6.0 * NU);
    assert_close("cylindrical clamp, mean tip w", mean_disp(&s, 1)[2], tip_force(f, L - clamp, i, a, kappa_circ));
}

#[test]
fn unknown_face_name_is_rejected() {
    let d = beam_dir("unknown");
    std::fs::write(
        d.join("job.in.json"),
        json!({ "model": "part.stl", "faceMap": "faces.json", "mode": "check", "voxelSizeMm": 1.0,
                "material": { "e0": E, "nu": NU },
                "bcs": [ { "kind": "fixed", "select": { "faces": ["nope"] } } ] })
        .to_string(),
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_filasim-native")).arg("run").arg(d.join("job.in.json")).arg("--out").arg(d.join("out")).output().unwrap();
    assert!(!st.status.success());
    assert!(String::from_utf8_lossy(&st.stderr).contains("unknown face \"nope\""));
}

/// Loads that act at different times must not cancel each other out.
#[test]
fn load_cases_are_solved_one_by_one() {
    let d = beam_dir("cases");
    let force = |f: f64| json!([{ "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, f] }]);
    let s = run_check(
        &d,
        json!({ "bcs": [{ "kind": "fixed", "select": { "faces": ["x0"] } }],
                "loadCases": [{ "name": "down", "bcs": force(-10.0) }, { "name": "up", "bcs": force(20.0) }] }),
        1.0,
        1.2,
    );
    let i = B * H.powi(3) / 12.0;
    for (k, name, f) in [(0, "down", -10.0), (1, "up", 20.0)] {
        let c = &s["cases"][k];
        assert_eq!(c["case"], name);
        assert_close(name, mean_disp(c, 1)[2], tip_force(f, L, i, B * H, kappa_rect()));
    }
    // The headline is the case that bends the part most.
    assert_eq!(s["case"], "up");
}

#[test]
fn optimizer_weighs_load_cases_instead_of_adding_them() {
    let d = beam_dir("cases_opt");
    let force = |f: [f64; 3]| json!([{ "kind": "force", "select": { "faces": ["x1"] }, "force": f }]);
    let run = |cases: Value| {
        let s = run_check(
            &d,
            json!({ "mode": "optimize", "bcs": [{ "kind": "fixed", "select": { "faces": ["x0"] } }], "loadCases": cases,
                    "optimize": { "solid": true, "budgetPct": 40, "retainBc": true, "baselines": false, "fastCheck": true },
                    "export": { "refine": 1, "smoothPasses": 0, "formats": ["stl"] } }),
            1.25,
            1.2,
        );
        // Spread of the material across the width and height, from the exported shape.
        let stl = std::fs::read(d.join("out/shape_fine.stl")).unwrap();
        let mut spread = [0f64; 2];
        for t in stl[84..].chunks_exact(50) {
            for v in 0..3 {
                for (k, s) in spread.iter_mut().enumerate() {
                    let o = 12 + 12 * v + 4 * (k + 1);
                    *s += (f32::from_le_bytes(t[o..o + 4].try_into().unwrap()) as f64 - 5.0).abs();
                }
            }
        }
        (s["massFrac"].as_f64().unwrap(), spread[1] / spread[0])
    };
    // Opposite loads: their sum is zero, a design exists only if they are kept apart.
    let (mass, z_only) = run(json!([{ "bcs": force([0., 0., -10.]) }, { "bcs": force([0., 0., 10.]) }]));
    assert!(mass > 0.2 && mass < 0.6, "mass fraction {mass}");
    // A case across the width moves material from the height into the width.
    let (_, both) = run(json!([{ "bcs": force([0., 0., -10.]) }, { "bcs": force([0., 10., 0.]) }]));
    eprintln!("height/width spread: z only {z_only:.3}, z and y {both:.3}");
    assert!(both < z_only, "{both} vs {z_only}");
}

#[test]
fn displacement_with_exact_boundary_follows_the_thickness() {
    // Thickness and cell mostly do not fit each other. Without the exact boundary the error then depends on where the
    // surface happens to cut the cells.
    let (l, b) = (80.0, 10.0);
    for (t, voxel) in [(3.0, 1.2), (3.5, 1.7), (5.0, 1.7), (5.0, 2.0), (7.0, 2.0), (7.0, 2.12)] {
        let d = workdir(&format!("exact_{t}_{voxel}"));
        let (tris, names) = beam_of(l, b, t);
        write_model(&d, &tris, &names);
        let force = t.powi(3) / 50.0;
        let s = run_check(
            &d,
            json!({ "exactBoundary": true, "bcs": [
                { "kind": "fixed", "select": { "faces": ["x0"] } },
                { "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, -force] } ] }),
            voxel,
            1.2,
        );
        assert_eq!(s["converged"], true);
        let ratio = s["maxSurfaceDisplacement"].as_f64().unwrap()
            / tip_force(force, l, b * t.powi(3) / 12.0, b * t, kappa_rect());
        eprintln!("thickness {t}, cell {voxel}: {ratio:.3} of beam theory");
        assert!((0.88..=1.05).contains(&ratio), "thickness {t}, cell {voxel}: {ratio:.3} of beam theory");
    }
}

#[test]
fn safety_factor_matches_strength_over_stress() {
    // Pulled along x with 10 MPa: 40 MPa strength give a factor of 4. The sideways free support keeps the stress even.
    let d = beam_dir("safety");
    let s = run_check(
        &d,
        json!({ "bcs": [
            { "kind": "displacement", "select": { "faces": ["x0"] }, "axes": [true, false, false] },
            { "kind": "elastic", "select": { "faces": ["y0"] }, "stiffnessNPerMm3": 0.001 },
            { "kind": "elastic", "select": { "faces": ["z0"] }, "stiffnessNPerMm3": 0.001 },
            { "kind": "force", "select": { "faces": ["x1"] }, "force": [1000.0, 0, 0] } ] }),
        1.0,
        1.2,
    );
    // The lowest cell counts; at the loaded edges it lies a little above the mean stress, never below
    let sf = s["safety"]["sf"].as_f64().unwrap();
    assert!((3.6..=4.02).contains(&sf), "safety factor {sf}, by hand 4.0");
}

#[test]
fn safety_factor_in_bending_is_read_at_the_outer_fibre() {
    // Force and moment at the tip; by hand M/W at the place the driver names. Two, five and ten cells over the
    // thickness: read in the middle of the cells the factor came out up to 2.3 times too high.
    let d = beam_dir("bending");
    let (force, moment) = (10.0, 1000.0);
    for (kind, load) in [("force", json!([0, 0, -force])), ("moment", json!([0, moment, 0]))] {
        for voxel in [5.0, 2.0, 1.0] {
            let mut tip = json!({ "kind": kind, "select": { "faces": ["x1"] } });
            tip[if kind == "force" { "force" } else { "momentNmm" }] = load.clone();
            let s = run_check(&d, json!({ "bcs": [{ "kind": "fixed", "select": { "faces": ["x0"] } }, tip] }), voxel, 1.2);
            let safety = &s["safety"];
            let x = safety["worst"]["x"].as_f64().unwrap();
            let m = if kind == "force" { force * (L - x) } else { moment };
            let ratio = safety["sf"].as_f64().unwrap() * m / (B * H * H / 6.0) / 40.0;
            assert!((0.85..=1.05).contains(&ratio), "{kind}, cell {voxel}: {ratio:.3} of the hand calculation at x = {x}");
            assert!(safety["surfaceUnread"].as_f64().unwrap() < 0.01);
        }
    }
}

#[test]
fn safety_factor_follows_the_true_thickness_and_direction() {
    // Thicknesses that do not fit the cells, and beams turned about y against the grid. With whole boundary cells the
    // factor came out up to 59 % too high here. Too low is tolerated further, most of all at 45 degrees.
    let (l, b) = (80.0, 20.0);
    let cases = [(3.0, 0.0), (5.0, 0.0), (7.0, 0.0), (3.0, 10.0), (5.0, 20.0), (4.0, 30.0), (4.0, 45.0)];
    for (t, deg) in cases {
        let d = workdir(&format!("true_{t}_{deg}"));
        let (sin, cos) = f64::to_radians(deg).sin_cos();
        let (mut tris, names) = beam_of(l, b, t);
        for v in tris.iter_mut().flat_map(|t| &mut t.v) {
            let (x, z) = (v[0] as f64, v[2] as f64);
            v[0] = (x * cos + z * sin) as f32;
            v[2] = (z * cos - x * sin) as f32;
        }
        write_model(&d, &tris, &names);
        // Ten MPa by hand at the clamp, equal strength in all directions
        let force = 10.0 * b * t * t / 6.0 / l;
        let s = run_check(
            &d,
            json!({ "exactBoundary": true,
                    "material": { "e0": E, "nu": NU, "density": 1.2, "strength": 40, "strengthZ": 40 },
                    "bcs": [
                { "kind": "fixed", "select": { "faces": ["x0"] } },
                { "kind": "force", "select": { "faces": ["x1"] }, "force": [-force * sin, 0, -force * cos] } ] }),
            2.0,
            1.2,
        );
        let safety = &s["safety"];
        let at = |k: &str| safety["worst"][k].as_f64().unwrap();
        let x = at("x") * cos - at("z") * sin;
        let ratio = safety["sf"].as_f64().unwrap() * (l - x) / l / 4.0;
        eprintln!("thickness {t}, {deg} degrees: {ratio:.3} of the hand calculation at x = {x:.1}");
        assert!((0.7..=1.06).contains(&ratio), "thickness {t}, {deg} degrees: {ratio:.3} of the hand calculation");
    }
}

#[test]
fn safety_factor_under_a_screw_head_errs_on_the_safe_side() {
    // Boss of 8 mm held in its 5.5 mm bore, pressed on both sides by a ring 10/5.5 mm with 800 N, about 15 MPa, and
    // hardly wider than the ring. On a fine grid the largest stress is 0.66 of the pressure. Coarse cells
    // read up to three times that beside the ring, because nodes with hardly any material carry load there. Leaving
    // such readings out would also hide bending in the short beam below, so only the lower bound matters.
    let (h, n) = (8.0, 48);
    let mut tris = Vec::new();
    let at = |r: f64, k: usize, z: f64| {
        let (sin, cos) = (2.0 * PI * k as f64 / n as f64).sin_cos();
        [r * cos, r * sin, z]
    };
    for k in 0..n {
        for (r0, r1, low, high) in [(2.75, 5.0, 1, 2), (5.0, 5.3, 3, 3)] {
            quad(&mut tris, at(r0, k, h), at(r1, k, h), at(r1, k + 1, h), at(r0, k + 1, h), high);
            quad(&mut tris, at(r0, k, 0.0), at(r0, k + 1, 0.0), at(r1, k + 1, 0.0), at(r1, k, 0.0), low);
        }
        quad(&mut tris, at(2.75, k, 0.0), at(2.75, k, h), at(2.75, k + 1, h), at(2.75, k + 1, 0.0), 0);
        quad(&mut tris, at(5.3, k, 0.0), at(5.3, k + 1, 0.0), at(5.3, k + 1, h), at(5.3, k, h), 3);
    }
    let d = workdir("screw_head");
    write_model(&d, &tris, &["bore", "far end", "head", "rest"]);
    for voxel in [1.51, 1.25, 1.0, 0.6] {
        let s = run_check(
            &d,
            json!({ "exactBoundary": true,
                    "material": { "e0": E, "nu": NU, "density": 1.2, "strength": 40, "strengthZ": 40 },
                    "bcs": [{ "kind": "fixed", "select": { "faces": ["bore"] } },
                            { "kind": "force", "select": { "faces": ["head"] }, "force": [0, 0, -800] },
                            { "kind": "force", "select": { "faces": ["far end"] }, "force": [0, 0, 800] }] }),
            voxel,
            1.2,
        );
        let stress = 40.0 / s["safety"]["sf"].as_f64().unwrap() / 14.6;
        eprintln!("cell {voxel}: {stress:.2} of the pressure at {}", s["safety"]["worst"]);
        assert!((0.6..=2.2).contains(&stress), "cell {voxel}: {stress:.2} of the pressure");
    }
}

#[test]
fn safety_factor_next_to_a_point_load_keeps_the_bending() {
    // Short beam 40 x 20 x 6 mm on two 5 mm wide supports, 1500 N on 4 mm in the middle. A plane calculation with 0.1 mm
    // elements gives 57.3 MPa at the edge of the load.
    let (w, h) = (20.0, 6.0);
    let xs = [0.0, 5.0, 18.0, 22.0, 35.0, 40.0];
    let mut tris = Vec::new();
    for (i, x) in xs.windows(2).enumerate() {
        let (a, b) = (x[0], x[1]);
        quad(&mut tris, [a, 0., h], [b, 0., h], [b, w, h], [a, w, h], if i == 2 { 1 } else { 2 });
        quad(&mut tris, [a, 0., 0.], [a, w, 0.], [b, w, 0.], [b, 0., 0.], if i % 4 == 0 { 0 } else { 2 });
        quad(&mut tris, [a, 0., 0.], [b, 0., 0.], [b, 0., h], [a, 0., h], 2);
        quad(&mut tris, [a, w, 0.], [a, w, h], [b, w, h], [b, w, 0.], 2);
    }
    quad(&mut tris, [0., 0., 0.], [0., 0., h], [0., w, h], [0., w, 0.], 2);
    quad(&mut tris, [40., 0., 0.], [40., w, 0.], [40., w, h], [40., 0., h], 2);
    let d = workdir("point_load");
    write_model(&d, &tris, &["supports", "load", "rest"]);
    // Three, four and six cells over the thickness still read less than the fine calculation
    for (voxel, least) in [(2.0, 0.70), (1.5, 0.80), (1.0, 0.90)] {
        let s = run_check(
            &d,
            json!({ "exactBoundary": true,
                    "material": { "e0": 2000, "nu": 0.35, "density": 1.2, "strength": 200, "strengthZ": 200 },
                    "bcs": [{ "kind": "fixed", "select": { "faces": ["supports"] } },
                            { "kind": "force", "select": { "faces": ["load"] }, "force": [0, 0, -1500] }] }),
            voxel,
            1.2,
        );
        let ratio = 200.0 / s["safety"]["sf"].as_f64().unwrap() / 57.3;
        eprintln!("cell {voxel}: {ratio:.2} of the fine calculation");
        // Averaging over a fixed length must not lose the bending either
        let local = 200.0 / s["safety"]["sfLocal"].as_f64().unwrap() / 57.3;
        assert!((0.9 * ratio..=ratio).contains(&local), "cell {voxel}: {local:.2} averaged, {ratio:.2} at the peak");
        assert!((least..=1.1).contains(&ratio), "cell {voxel}: {ratio:.2} of the fine calculation");
    }
}

#[test]
fn lightest_infill_aims_at_the_factor_it_reports() {
    let d = beam_dir("lightest");
    let force = json!([{ "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, -30] }]);
    let s = run_check(
        &d,
        json!({ "mode": "optimize", "compositeSkin": true, "bcs": [{ "kind": "fixed", "select": { "faces": ["x0"] } }],
                "loadCases": [{ "name": "LF1", "bcs": force }],
                "optimize": { "goal": "strength", "sfTarget": 1.8, "budgetPct": 20, "floorPct": 10, "capPct": 70, "exponent": 1.34, "coeff": 0.69,
                              "perimeters": 2, "lineWidth": 0.45, "topBottomLayers": 5, "layerHeight": 0.2, "baselines": false } }),
        1.0,
        1.2,
    );
    let sf = s["cases"][0]["safety"]["sf"].as_f64().unwrap();
    // The walls alone carry a factor of 1.3 by hand, so infill has to help
    eprintln!("factor {sf}, infill {}", s["meanInfill"]);
    assert!((1.75..=2.6).contains(&sf), "factor {sf}");
}

#[test]
fn infill_design_is_recalculated_under_every_state() {
    let d = beam_dir("verify");
    let force = |f: f64| json!([{ "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, f] }]);
    let run = |voxel: f64| {
        run_check(
            &d,
            json!({ "mode": "optimize", "compositeSkin": true, "bcs": [{ "kind": "fixed", "select": { "faces": ["x0"] } }],
                    "loadCases": [{ "name": "aim", "bcs": force(-10.0) }],
                    "verifyCases": [{ "name": "aim", "bcs": force(-10.0) }, { "name": "twice", "bcs": force(-20.0) }],
                    "optimize": { "budgetPct": 20, "exponent": 1.34, "coeff": 0.69, "perimeters": 2, "lineWidth": 0.45, "topBottomLayers": 5, "layerHeight": 0.2, "baselines": false } }),
            voxel,
            1.2,
        )
    };
    let s = run(1.25);
    let u = |k: usize| s["cases"][k]["maxDisplacement"].as_f64().unwrap();
    assert_eq!((&s["cases"][0]["case"], &s["cases"][1]["case"]), (&json!("aim"), &json!("twice")));
    assert_close("twice the load", u(1), 2.0 * u(0));
    assert_close("same design as reported", u(0), s["maxDisplacement"].as_f64().unwrap());
    assert!(s["cases"][1]["safety"]["sf"].as_f64().unwrap() > 1.0);
    // Walls count with their true share: the mass does not depend on the grid
    assert_close("mass on a finer grid", run(1.0)["massGrams"].as_f64().unwrap(), s["massGrams"].as_f64().unwrap());
}

#[test]
fn safety_factor_at_a_sharp_edge_does_not_follow_the_cells() {
    // L of 10 mm thick legs, 40 mm long, clamped at the top and pressed down at the end. The stress in the inner edge has
    // no limit: the finer the cells, the higher the peak. Averaged over a fixed length it settles.
    let (l, t, w) = (40.0, 10.0, 20.0);
    let outline = [[0.0, 0.0], [l, 0.0], [l, t], [t, t], [t, l], [0.0, l]];
    let mut tris = Vec::new();
    for (i, p) in outline.iter().enumerate() {
        let q = outline[(i + 1) % outline.len()];
        let face = match i { 1 => 1, 4 => 0, _ => 2 };
        quad(&mut tris, [p[0], 0., p[1]], [p[0], w, p[1]], [q[0], w, q[1]], [q[0], 0., q[1]], face);
    }
    for (a, b) in [([0., 0.], [t, t]), ([t, 0.], [l, t]), ([0., t], [t, l])] {
        quad(&mut tris, [a[0], 0., a[1]], [b[0], 0., a[1]], [b[0], 0., b[1]], [a[0], 0., b[1]], 2);
        quad(&mut tris, [a[0], w, a[1]], [a[0], w, b[1]], [b[0], w, b[1]], [b[0], w, a[1]], 2);
    }
    let d = workdir("sharp_edge");
    write_model(&d, &tris, &["top", "end", "rest"]);
    let found: Vec<(f64, f64)> = [1.0, 0.5]
        .iter()
        .map(|voxel| {
            let s = run_check(
                &d,
                json!({ "exactBoundary": true, "material": { "e0": E, "nu": NU, "density": 1.2, "strength": 200, "strengthZ": 200 },
                        "bcs": [{ "kind": "fixed", "select": { "faces": ["top"] } },
                                { "kind": "force", "select": { "faces": ["end"] }, "force": [0, 0, -500] }] }),
                *voxel,
                1.2,
            );
            let value = |k: &str| s["safety"][k].as_f64().unwrap();
            (value("sf"), value("sfLocal"))
        })
        .collect();
    eprintln!("peak and average with 1 and 0.5 mm cells: {found:?}");
    assert!(found[1].0 < 0.85 * found[0].0, "the peak keeps rising: {found:?}");
    assert!((found[1].1 / found[0].1 - 1.0).abs() < 0.08, "the average settles: {found:?}");
}

#[test]
fn infill_design_is_judged_on_a_second_grid() {
    let d = beam_dir("second_grid");
    let run = |second: f64, rods: Value| {
        run_check(
            &d,
            json!({ "mode": "optimize", "compositeSkin": true, "secondVoxelSizeMm": second, "solidRods": rods,
                    "bcs": [{ "kind": "fixed", "select": { "faces": ["x0"] } }, { "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, -10] }],
                    "optimize": { "budgetPct": 20, "exponent": 1.34, "coeff": 0.69, "perimeters": 2, "lineWidth": 0.45, "topBottomLayers": 5, "layerHeight": 0.2, "baselines": false } }),
            1.25,
            1.2,
        )
    };
    // Taken over to equal cells nothing may change
    let same = run(1.25, json!([]));
    // The zones are what gets printed, so they must come out beside the numbers
    let zones = std::fs::read_dir(d.join("out")).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("region")).count();
    assert!(zones > 0 && Some(zones as u64) == same["regionCount"].as_u64(), "{zones} zone files: {same}");
    for k in ["/maxDisplacement", "/safety/sf", "/safety/sfLocal"] {
        let value = |v: &Value| v["cases"][0].pointer(k).and_then(Value::as_f64).unwrap();
        assert!((value(&same["secondGrid"]) / value(&same) - 1.0).abs() < 1e-5, "{k}: {same}");
    }
    let finer = run(0.8, json!([]));
    let bend = |v: &Value| v["cases"][0]["maxDisplacement"].as_f64().unwrap();
    let ratio = bend(&finer["secondGrid"]) / bend(&finer);
    assert!((0.9..=1.15).contains(&ratio), "{ratio}");
    // A solid rod through the infill weighs what it is filled with
    let rod = run(1.25, json!([{ "base": [20.0, 5.0, 0.0], "axis": [0, 0, 1], "radius": 4.0, "height": 10.0 }]));
    let mass = |v: &Value| v["massGrams"].as_f64().unwrap();
    assert!(mass(&rod) > mass(&same), "{} {}", mass(&rod), mass(&same));
}

/// Block 40 high on a wall face of 60 × 20 mm at x = 0, pressed with 100 N acting `off` mm beside its middle.
fn block_on_wall(name: &str, kind: &str, off: f64, voxel: f64) -> Value {
    let d = workdir(name);
    let (h, b, l, n) = (40.0, 60.0, 20.0, 100.0);
    // The face on the wall gets a square in its middle that keeps the block from sliding
    let (mut tris, names) = beam_of(h, b, l);
    tris.retain(|t| t.face != 0);
    let (ys, zs) = ([0.0, 25.0, 35.0, b], [0.0, 5.0, 15.0, l]);
    for i in 0..3 {
        for k in 0..3 {
            let face = if (i, k) == (1, 1) { 6 } else { 0 };
            let p = |y: f64, z: f64| [0.0, y, z];
            quad(&mut tris, p(ys[i], zs[k]), p(ys[i], zs[k + 1]), p(ys[i + 1], zs[k + 1]), p(ys[i + 1], zs[k]), face);
        }
    }
    let names: Vec<&str> = names.into_iter().chain(["middle"]).collect();
    write_model(&d, &tris, &names);
    run_check(
        &d,
        json!({ "exactBoundary": true, "surface": true, "bcs": [
            { "kind": kind, "select": { "faces": ["x0", "middle"] }, "stiffnessNPerMm3": 1.0 },
            { "kind": "displacement", "select": { "faces": ["middle"] }, "axes": [false, true, true] },
            { "kind": "force", "select": { "faces": ["x1"] }, "force": [-n, 0, 0] },
            { "kind": "moment", "select": { "faces": ["x1"] }, "momentNmm": [0, 0, n * off] } ] }),
        voxel,
        1.2,
    )
}

#[test]
fn a_wall_that_only_pushes_gapes() {
    // By hand: the pressure falls linearly to zero over 3 (b/2 - e) = 30 mm and is 2 N / (30 * 20) = 0.333 MPa at the
    // edge. With 1 N/mm³ the edge sinks in 0.333 mm, and the turning moves the top sideways by 0.444 mm.
    let by_hand = (1.0f64 / 3.0).hypot(4.0 / 9.0);
    for voxel in [2.0, 1.0] {
        let s = block_on_wall(&format!("gape_{voxel}"), "press_only", 20.0, voxel);
        assert_eq!(s["converged"], true, "{s}");
        assert_close("displacement of the gaping block", s["maxSurfaceDisplacement"].as_f64().unwrap(), by_hand);
        let share = s["pressing"].as_f64().unwrap();
        assert!((0.47..=0.54).contains(&share), "pressing share {share}, by hand 0.5");
        assert_close("reaction", s["reactions"][0]["force"][0].as_f64().unwrap() + s["reactions"][1]["force"][0].as_f64().unwrap(), 100.0);
    }
    // Inside the core of the section (e < b/6) nothing gapes, and both kinds of support agree
    let [one, two] = ["press_only", "elastic"].map(|k| block_on_wall(&format!("core_{k}"), k, 5.0, 2.0));
    assert_eq!(one["pressing"], 1.0);
    let mm = |s: &Value| s["maxSurfaceDisplacement"].as_f64().unwrap();
    assert_close("no gap", mm(&one), mm(&two));
}

#[test]
fn surface_result_covers_every_corner() {
    let s = block_on_wall("surface", "press_only", 20.0, 2.0);
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vad_interface_surface/out");
    let read = |f: &str| -> Vec<f32> {
        let b = std::fs::read(out.join(f)).unwrap();
        b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
    };
    let (points, values) = (read("surface.bin"), read("surface_0.bin"));
    assert_eq!(points.len() / 3, values.len() / 4);
    let largest = values.chunks_exact(4).map(|v| v[..3].iter().map(|x| x * x).sum::<f32>().sqrt()).fold(0.0, f32::max);
    assert_close("largest corner", largest as f64, s["maxSurfaceDisplacement"].as_f64().unwrap());
    assert!(values.chunks_exact(4).any(|v| v[3].is_finite()));
}

/// Corners of a cell in the order of its forces.
const CORNERS: [[usize; 3]; 8] =
    [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0], [0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]];

/// What the cells on one side of a plane take up at the corners they share with the other side is the section force
/// there, also across cut cells and for a slanted plane. Cantilever 9.3 mm high, so the top row of cells is cut; 20 N down at the tip.
#[test]
fn cell_forces_give_the_section_force() {
    let (f, h) = (20.0, 9.3);
    let dir = workdir("cell_forces");
    let (tris, names) = beam_of(L, B, h);
    write_model(&dir, &tris, &names);
    let sum = run_check(
        &dir,
        json!({ "exactBoundary": true, "cellForces": true, "bcs": [
            { "kind": "fixed", "select": { "faces": ["x0"] } },
            { "kind": "force", "force": [0, 0, -f], "select": { "faces": ["x1"] } },
        ] }),
        1.0,
        0.0,
    );
    let out = dir.join("out");
    let words = |file: &str| -> Vec<[u8; 4]> {
        std::fs::read(out.join(file)).unwrap().chunks_exact(4).map(|b| [b[0], b[1], b[2], b[3]]).collect()
    };
    let cells: Vec<usize> = words("cells.u32").into_iter().map(|b| u32::from_le_bytes(b) as usize).collect();
    let forces: Vec<f64> = words("cell_forces_0.f32").into_iter().map(|b| f32::from_le_bytes(b) as f64).collect();
    let g = &sum["cellForces"];
    assert_eq!(g["filled"], cells.len());
    assert_eq!(forces.len(), 24 * cells.len());
    let n: Vec<usize> = (0..3).map(|i| g["cells"][i].as_u64().unwrap() as usize).collect();
    let (size, corner) = (g["h"].as_f64().unwrap(), [0, 1, 2].map(|i| g["corner"][i].as_f64().unwrap()));
    for slant in [0.0, 0.7] {
        // Plane through (40, 5, 4.65): first the corners of the near side, then the forces beyond at those
        let (mut shared, mut force, mut moment) = (HashSet::new(), [0.0; 3], 0.0);
        for beyond in [false, true] {
            for (i, c) in cells.iter().enumerate() {
                let place = [c % n[0], c / n[0] % n[1], c / (n[0] * n[1])];
                let at = |k: usize, off: f64| corner[k] + size * (place[k] as f64 + off);
                if (at(0, 0.5) - 40.0 + slant * (at(2, 0.5) - 0.5 * h) >= 0.0) != beyond {
                    continue;
                }
                for (l, o) in CORNERS.iter().enumerate() {
                    let node: [usize; 3] = std::array::from_fn(|k| place[k] + o[k]);
                    if !beyond {
                        shared.insert(node);
                    } else if shared.contains(&node) {
                        let v = &forces[24 * i + 3 * l..24 * i + 3 * l + 3];
                        (0..3).for_each(|d| force[d] += v[d]);
                        // About the y axis through (40, 4.65)
                        moment += (at(2, o[2] as f64) - 0.5 * h) * v[0] - (at(0, o[0] as f64) - 40.0) * v[2];
                    }
                }
            }
        }
        // It holds the tip load in balance
        assert!(force[0].abs() < 0.01 * f && force[1].abs() < 0.01 * f, "{force:?}");
        assert_close("shear", force[2], f);
        assert_close("moment", moment, -f * 60.0);
    }
}

#[test]
fn a_part_pulled_off_the_wall_is_an_error() {
    let d = beam_dir("lifted");
    std::fs::write(
        d.join("job.in.json"),
        json!({ "model": "part.stl", "faceMap": "faces.json", "mode": "check", "voxelSizeMm": 2.0, "exactBoundary": true,
                "material": { "e0": E, "nu": NU, "density": 1.2, "strength": 40, "strengthZ": 28 }, "bcs": [
            { "kind": "press_only", "select": { "faces": ["x0"] } },
            { "kind": "displacement", "select": { "faces": ["x0"] }, "axes": [false, true, true] },
            { "kind": "force", "select": { "faces": ["x1"] }, "force": [10, 0, 0] } ] })
        .to_string(),
    )
    .unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_filasim-native"))
        .arg("run").arg(d.join("job.in.json")).arg("--out").arg(d.join("out")).output().unwrap();
    assert!(!run.status.success());
    let text = String::from_utf8_lossy(&run.stderr);
    assert!(text.contains("lifts off"), "{text}");
}

#[test]
fn sharp_layout_from_a_coarse_start_comes_as_a_field() {
    // Cantilever 100 x 10 x 40, a third of the material may stay
    let d = workdir("field");
    let (tris, names) = beam_of(100.0, 10.0, 40.0);
    write_model(&d, &tris, &names);
    let layout = |projection: bool, coarse: Value| {
        let s = run_check(
            &d,
            json!({ "mode": "optimize", "coarseCells": coarse, "bcs": [
                { "kind": "fixed", "select": { "faces": ["x0"] } },
                { "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, -50] } ],
                "optimize": { "solid": true, "budgetPct": 35, "retainBc": true, "projection": projection, "baselines": false,
                              "fastCheck": true, "maxIter": 60 },
                "export": { "field": "density.bin", "formats": [] } }),
            2.0,
            1.2,
        );
        let f = &s["field"];
        let n: Vec<usize> = f["cells"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
        let data = std::fs::read(d.join("out").join(f["file"].as_str().unwrap())).unwrap();
        let x: Vec<f32> = data.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        assert_eq!(x.len(), n.iter().product::<usize>(), "{f}");
        assert!(x.iter().all(|v| (-1e-3..=1.001).contains(v)), "{f}");
        assert!(!d.join("out/shape_fine.stl").exists());
        // Share of the block above the middle density, the surface the shape is made from
        (x.iter().filter(|v| **v >= 0.5).count() as f64 * f["h"].as_f64().unwrap().powi(3) / 40_000.0, s)
    };
    let (sharp, s) = layout(true, json!(1500));
    eprintln!("sharp {sharp:.3}, iterations {}, converged {}", s["iterations"], s["converged"]);
    assert!((sharp - 0.35).abs() < 0.05, "share above the middle {sharp}");
    let (plain, _) = layout(false, Value::Null);
    eprintln!("without projection {plain:.3}");
}

#[test]
fn material_that_stays_counts_in_the_layout() {
    // The same cantilever with a block on top of its tip that stays: 20 x 10 x 20 mm, a tenth of the part, bears no load
    let d = workdir("solid_body");
    let (tris, names) = beam_of(100.0, 10.0, 40.0);
    write_model(&d, &tris, &names);
    let (block, _) = beam_of(20.0, 10.0, 20.0);
    let moved: Vec<Tri> =
        block.iter().map(|t| Tri { v: t.v.map(|p| [p[0] + 78.0, p[1], p[2] + 20.0]), face: 0 }).collect();
    let stl = d.join("other");
    std::fs::create_dir_all(&stl).unwrap();
    write_model(&stl, &moved, &["x0"]);
    std::fs::rename(stl.join("part.stl"), d.join("kept.stl")).unwrap();
    let s = run_check(
        &d,
        json!({ "mode": "optimize", "solidBody": "kept.stl", "bcs": [
            { "kind": "fixed", "select": { "faces": ["x0"] } },
            { "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, -50] } ],
            "optimize": { "solid": true, "budgetPct": 35, "budgetOfPart": true, "projection": true, "baselines": false,
                          "fastCheck": true, "maxIter": 40 },
            "export": { "field": "density.bin", "formats": [] } }),
        2.0,
        1.2,
    );
    let mass = s["massFrac"].as_f64().unwrap();
    assert!((mass - 0.35).abs() < 0.02, "the budget counts what stays: {mass}");
    let f = &s["field"];
    let n: Vec<usize> = f["cells"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
    let corner: Vec<f64> = f["corner"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    let data = std::fs::read(d.join("out").join(f["file"].as_str().unwrap())).unwrap();
    let h = f["h"].as_f64().unwrap();
    for (c, b) in data.chunks_exact(4).enumerate() {
        let place = [c % n[0], c / n[0] % n[1], c / (n[0] * n[1])];
        let p: [f64; 3] = std::array::from_fn(|a| corner[a] + (place[a] as f64 + 0.5) * h);
        if p[0] > 79.0 && p[0] < 97.0 && p[1] > 1.0 && p[1] < 9.0 && p[2] > 21.0 && p[2] < 39.0 {
            assert!(f32::from_le_bytes(b.try_into().unwrap()) > 0.99, "{p:?}");
        }
    }
}

#[test]
fn a_loose_shred_does_not_end_the_check() {
    // The cantilever with a cube of 3 mm floating above it
    let d = workdir("shred");
    let (mut tris, names) = beam();
    let (cube, _) = beam_of(3.0, 3.0, 3.0);
    tris.extend(cube.iter().map(|t| Tri { v: t.v.map(|p| [p[0] + 20.0, p[1] + 3.0, p[2] + H as f32 + 4.0]), face: 5 }));
    write_model(&d, &tris, &names);
    let setup = json!({ "bcs": [
        { "kind": "fixed", "select": { "faces": ["x0"] } },
        { "kind": "force", "select": { "faces": ["x1"] }, "force": [0, 0, -10] } ] });
    let s = run_check(&d, setup, 1.0, 1.2);
    let i = B * H.powi(3) / 12.0;
    assert_close("with a shred, mean tip w", mean_disp(&s, 1)[2], tip_force(-10.0, L, i, B * H, kappa_rect()));
}

/// A flat column, clamped at one end and pressed at the other, 9.3 mm thick so that the cells at its surface are cut.
/// Euler: F = π²·E·I / (4·l²).
#[test]
fn a_column_gives_way_at_eulers_load() {
    let d = workdir("buckling");
    let (l, b, h) = (160.0, 20.0, 9.3);
    let (t, n) = beam_of(l, b, h);
    write_model(&d, &t, &n);
    let bcs = json!([
        { "kind": "fixed", "select": { "faces": ["x0"] } },
        { "kind": "force", "select": { "faces": ["x1"] }, "force": [-100, 0, 0] }
    ]);
    let s = run_check(&d, json!({ "bcs": bcs, "buckling": 1, "exactBoundary": true }), 2.0, 1.0);
    let want = PI * PI * E * b * h.powi(3) / 12.0 / (4.0 * l * l) / 100.0;
    // Cells with straight edges are too stiff in bending, here by about 3 %
    assert_close("factor", s["buckling"]["factors"][0].as_f64().unwrap() / 1.03, want);
    assert!((s["buckling"]["places"][0][0].as_f64().unwrap() - l).abs() < 1.0, "the free end moves most");
    let data = std::fs::read(d.join("out/buckling_0.f32")).unwrap();
    let values: Vec<f32> = data.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let points: Vec<&[f32]> = values.chunks_exact(9).collect();
    let area = points.iter().map(|p| p[3] as f64).sum::<f64>();
    assert_close("surface", area, 2.0 * (l * b + b * h + l * h));
    // It bends over its thin side: near the clamp the broad faces hold the energy, the narrow ones hardly any
    let mean = |on: &dyn Fn(&[f32]) -> bool| {
        let found: Vec<f32> = points.iter().filter(|p| (20.0..40.0).contains(&p[0]) && on(p)).map(|p| p[8]).collect();
        found.iter().sum::<f32>() / found.len() as f32
    };
    let (broad, narrow) = (mean(&|p| p[2] > 9.2), mean(&|p| p[1] > 19.9 && (p[2] - 4.65).abs() < 2.0));
    assert!(broad > 10.0 * narrow, "{broad} {narrow}");
}
