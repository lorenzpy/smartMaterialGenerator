// SPDX-License-Identifier: AGPL-3.0-only
//! Faceted STEP (ISO 10303-21, AP203 `CONFIG_CONTROL_DESIGN`) writer.
//!
//! One `MANIFOLD_SOLID_BREP`: a closed shell of planar triangular
//! `ADVANCED_FACE`s with shared straight edges, millimetres. (The simpler
//! `FACETED_BREP` + `POLY_LOOP` form is rejected by OpenCascade — and with it
//! FreeCAD — which needs real surfaces.) CAD systems read it as a solid body
//! (measure, boolean, assemble); it is faceted, not parametric.

use std::collections::HashMap;
use std::fmt::Write;

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    (l > 1e-12).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

/// Write one closed, welded triangle mesh as a STEP solid. `positions` xyz (mm),
/// `indices` outward-facing (counter-clockwise seen from outside). Triangles with
/// repeated vertex ids are skipped.
pub fn write_faceted_step(positions: &[f32], indices: &[u32], name: &str) -> String {
    let ntri = indices.len() / 3;
    let mut s = String::with_capacity(ntri * 1500 + positions.len() * 60 + 2048);
    let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || " _-.".contains(*c)).collect();
    let safe = if safe.is_empty() { "part".to_string() } else { safe };
    s.push_str("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('smartMaterialGenerator optimized shape'),'2;1');\n");
    let _ = writeln!(s, "FILE_NAME('{safe}.step','',(''),(''),'smartMaterialGenerator','smartMaterialGenerator','');");
    s.push_str("FILE_SCHEMA(('CONFIG_CONTROL_DESIGN'));\nENDSEC;\nDATA;\n");
    s.push_str("#1=APPLICATION_CONTEXT('configuration controlled 3D designs of mechanical parts and assemblies');\n");
    s.push_str("#2=APPLICATION_PROTOCOL_DEFINITION('international standard','config_control_design',1994,#1);\n");
    s.push_str("#3=MECHANICAL_CONTEXT('none',#1,'mechanical');\n");
    let _ = writeln!(s, "#4=PRODUCT('{safe}','{safe}','',(#3));");
    s.push_str("#5=PRODUCT_RELATED_PRODUCT_CATEGORY('part','',(#4));\n#6=PRODUCT_DEFINITION_FORMATION('1','',#4);\n");
    s.push_str("#7=DESIGN_CONTEXT('',#1,'design');\n#8=PRODUCT_DEFINITION('design','',#6,#7);\n#9=PRODUCT_DEFINITION_SHAPE('','',#8);\n");
    s.push_str("#10=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n");
    s.push_str("#11=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n");
    s.push_str("#12=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n");
    s.push_str("#13=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-04),#10,'distance_accuracy_value','');\n");
    s.push_str("#14=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#13))GLOBAL_UNIT_ASSIGNED_CONTEXT((#10,#11,#12))REPRESENTATION_CONTEXT('',''));\n");
    s.push_str("#15=CARTESIAN_POINT('',(0.,0.,0.));\n#16=DIRECTION('',(0.,0.,1.));\n#17=DIRECTION('',(1.,0.,0.));\n#18=AXIS2_PLACEMENT_3D('',#15,#16,#17);\n");
    let mut next = 20usize;
    let nv = positions.len() / 3;
    let p = |v: u32| -> [f64; 3] { [positions[3 * v as usize] as f64, positions[3 * v as usize + 1] as f64, positions[3 * v as usize + 2] as f64] };
    // vertices used by at least one proper triangle
    let mut cp = vec![0usize; nv]; // CARTESIAN_POINT id
    let mut vp = vec![0usize; nv]; // VERTEX_POINT id
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(ntri);
    for t in indices.chunks_exact(3) {
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && unit(cross(sub(p(t[1]), p(t[0])), sub(p(t[2]), p(t[0])))).is_some() {
            tris.push([t[0], t[1], t[2]]);
        }
    }
    for t in &tris {
        for &v in t {
            if cp[v as usize] == 0 {
                let q = p(v);
                cp[v as usize] = next;
                vp[v as usize] = next + 1;
                let _ = writeln!(s, "#{}=CARTESIAN_POINT('',({:.6},{:.6},{:.6}));\n#{}=VERTEX_POINT('',#{});", next, q[0], q[1], q[2], next + 1, next);
                next += 2;
            }
        }
    }
    // one straight edge per undirected vertex pair
    let mut edge: HashMap<(u32, u32), usize> = HashMap::with_capacity(tris.len() * 3 / 2);
    for t in &tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let key = (a.min(b), a.max(b));
            if edge.contains_key(&key) {
                continue;
            }
            let (pa, pb) = (p(key.0), p(key.1));
            let d = unit(sub(pb, pa)).unwrap_or([1.0, 0.0, 0.0]);
            let (dir, vec, line, ec) = (next, next + 1, next + 2, next + 3);
            next += 4;
            let _ = writeln!(
                s,
                "#{dir}=DIRECTION('',({:.9},{:.9},{:.9}));\n#{vec}=VECTOR('',#{dir},1.);\n#{line}=LINE('',#{},#{vec});\n#{ec}=EDGE_CURVE('',#{},#{},#{line},.T.);",
                d[0], d[1], d[2], cp[key.0 as usize], vp[key.0 as usize], vp[key.1 as usize]
            );
            edge.insert(key, ec);
        }
    }
    let mut faces: Vec<usize> = Vec::with_capacity(tris.len());
    for t in &tris {
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let n = unit(cross(sub(b, a), sub(c, a))).unwrap();
        let r = unit(sub(b, a)).unwrap();
        let id = next;
        next += 11;
        // id: normal, +1 ref dir, +2 axis, +3 plane, +4..6 oriented edges, +7 loop, +8 bound, +9 face
        let _ = writeln!(s, "#{id}=DIRECTION('',({:.9},{:.9},{:.9}));\n#{}=DIRECTION('',({:.9},{:.9},{:.9}));", n[0], n[1], n[2], id + 1, r[0], r[1], r[2]);
        let _ = writeln!(s, "#{}=AXIS2_PLACEMENT_3D('',#{},#{id},#{});\n#{}=PLANE('',#{});", id + 2, cp[t[0] as usize], id + 1, id + 3, id + 2);
        for k in 0..3 {
            let (u, v) = (t[k], t[(k + 1) % 3]);
            let fwd = u < v;
            let ec = edge[&(u.min(v), u.max(v))];
            let _ = writeln!(s, "#{}=ORIENTED_EDGE('',*,*,#{ec},.{}.);", id + 4 + k, if fwd { 'T' } else { 'F' });
        }
        let _ = writeln!(s, "#{}=EDGE_LOOP('',(#{},#{},#{}));\n#{}=FACE_OUTER_BOUND('',#{},.T.);", id + 7, id + 4, id + 5, id + 6, id + 8, id + 7);
        let _ = writeln!(s, "#{}=ADVANCED_FACE('',(#{}),#{},.T.);", id + 9, id + 8, id + 3);
        faces.push(id + 9);
    }
    let (shell, brep, rep) = (next, next + 1, next + 2);
    let _ = write!(s, "#{shell}=CLOSED_SHELL('',(");
    for (i, f) in faces.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let _ = write!(s, "#{f}");
    }
    s.push_str("));\n");
    let _ = writeln!(s, "#{brep}=MANIFOLD_SOLID_BREP('{safe}',#{shell});");
    let _ = writeln!(s, "#{rep}=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#18,#{brep}),#14);");
    let _ = writeln!(s, "#{}=SHAPE_DEFINITION_REPRESENTATION(#9,#{rep});", next + 3);
    s.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    s
}
