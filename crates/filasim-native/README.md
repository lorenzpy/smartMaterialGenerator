# filasim-native

Headless, multi-core driver for the filaSim optimizer. Same engine as the browser
build (it links `filasim-wasm` as a library), without the browser: all CPU cores
(limit with `RAYON_NUM_THREADS`), no 4 GB WASM memory limit, JSON job in, files out.

```bash
cargo build --release -p filasim-native
target/release/filasim-native info part.stl          # bbox, triangles, largest faces + ids
target/release/filasim-native run job.json --out out # optimize + export
```

## Job file

```json
{ "model": "part.stl",
  "material": { "e0": 2000, "nu": 0.35, "density": 1.2, "strength": 40, "strengthZ": 28 },
  "targetCells": 150000,
  "bcs": [
    { "kind": "fixed", "select": { "box": [[-1,-1,-1],[36,2,10]], "normal": [0,-1,0], "tolDeg": 30 } },
    { "kind": "force", "select": { "patches": [5] }, "force": [0, 0, -50] } ],
  "optimize": { "solid": true, "budgetPct": 35, "verifyDesign": false, "baselines": false, "fastCheck": true },
  "export": { "refine": 3, "smoothPasses": 6, "toleranceMm": 0.02, "formats": ["stl", "step"] } }
```

- Units: mm, N, MPa, N·mm. `voxelSizeMm` or `targetCells` set the FE grid.
- BC kinds: `fixed`, `frictionless`, `displacement`, `elastic`, `force`, `pressure`, `bearing`, `moment`.
- `select`: `box` (triangle centre inside), `normal` + `tolDeg`, and/or `patches` (face ids from `info`).
- `optimize`: the `OptimizeOpts` object of the browser build (`solid: true` = shape optimization).
- `export` (needs `solid: true`): re-extracts the shape on a lattice `refine`× finer than the FE grid,
  smooths it, decimates to `toleranceMm` and writes `shape_fine.stl` and `shape.step`.
  `maxEdgeMm` defaults to 4 × the FE cell size so flat faces do not turn into slivers.

Output: `summary.json` (optimizer summary, wall time, threads, `fineMesh` stats), region STLs,
`shape.stl` (the app's own export), `shape_fine.stl`, `shape.step`.

## STEP

`shape.step` is one `MANIFOLD_SOLID_BREP` of planar triangular faces (AP203). OpenCascade reads it as one
valid solid with the same volume as the mesh (checked with CadQuery/OCP). It is faceted, not parametric:
good for measuring, boolean operations and assemblies, not for editing features.

## Measured (hook sample, 4 cores, 158k solid cells, 29 optimizer iterations)

| threads | optimize wall time |
|---|---|
| 1 | 236 s |
| 4 | 88 s (2.7x) |
