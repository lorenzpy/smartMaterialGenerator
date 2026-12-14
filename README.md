# smartMaterialGenerator

A fork of CNC Kitchen's [smartInfillGenerator / filaSim](https://github.com/CNCKitchen/smartInfillGenerator)
(base commit `9f8a4e0`, AGPL-3.0) that adds **multi-material optimization** and
**Fusion simulation import**. Everything runs in the browser (Rust → WASM, voxel FEM,
React + three.js).

> **Status: experimental.** All material values shipped with the multi-material
> feature are test values, not measured data. See [Known limits](#known-limits).

The original filaSim description (single-material infill optimization, export to
OrcaSlicer/Bambu 3MF) is kept in [docs/UPSTREAM-README.md](docs/UPSTREAM-README.md).

## What this fork adds

1. **Multi-material distribution** (N materials, any Poisson ratios). Distributes
   several materials in one part, trading deformation against cracking risk
   (failure index = von Mises stress / effective allowable, with
   `allowable = min(strength, E · allowable strain)`). Budgets limit the share of
   each material (mass or volume fraction). Cost budgets are not implemented yet.
2. **Fusion import.** Drop a Fusion simulation export (`.sdz`) together with the
   STEP file: supports, forces, moments and the study material are mapped onto the
   STEP faces automatically.
3. **Integrated UI.** No separate window: the feature lives in the existing steps
   and reuses the app's own material selector.

## Run it

Requires Node.js 18+. The prebuilt single-threaded WASM is committed in
`web/src/wasm/`, so no Rust toolchain is needed to start.

```sh
git clone -b smartMaterialGenerator https://github.com/lorenzpy/smartMaterialGenerator.git
cd smartMaterialGenerator/web
npm install
npm run dev:st      # http://localhost:5173
```

Two ways to start:

- `npm run dev` runs the **multi-threaded** WASM (`web/public/wasm-mt`, prebuilt). The dev
  server sends the cross-origin-isolation headers that threads need. Measured on 4 cores:
  one infill optimization of the sample part took 280 s instead of 403 s (about 1.4x; the
  pure solver scales about 2.4x to 2.6x natively).
- `npm run dev:st` runs the single-threaded build without the service worker; use it if
  threads do not start. `npm run build:st` creates the matching production build.

To rebuild the threaded module you need Rust nightly with `rust-src`, the
`wasm32-unknown-unknown` target and `wasm-bindgen-cli` 0.2.123: `npm run wasm:mt`.

On Windows PowerShell, clone with `git clone -c core.autocrlf=false ...`.

## How to use it

### Choose infill or shape optimization (you control it)

The optimization mode depends on the **material** chosen in step 3 *Properties*:

| Material type | Modes available in step 5 *Optimize* |
|---|---|
| FDM material (PLA, PETG, …) | graded infill, binary (hollow/solid), solid (Part Topo = new shape) |
| Isotropic material (aluminium, Fusion material, …) | solid (Part Topo) only |

An isotropic material removes the infill modes, because they need the print-stack
model of an FDM material. If you get a new shape instead of infill optimization,
check that an FDM material is selected. The Fusion import keeps your selected FDM
material and only adds the Fusion material to the list.

### Multi-material optimization

1. Step 3 *Properties*: select the main material as usual. Under **More materials**,
   click **+ Add another material** for each further material. Each uses the same
   selector as the main material. The library contains a placeholder
   "TPU 95A (Testwert)".
2. Step 5 *Optimize*: with at least one additional material the step shows the
   material distribution: objective weights (deformation vs cracking risk), maximum
   share per material, which material stays at supports and loads, and run
   settings (grid cells, iterations, filter radius, several starts). The run uses its
   own grid with about the requested number of solid cells (not snapped to the wall
   thickness). From 2400 cells on it first optimizes on a grid with 1/6 of the cells and
   continues on the fine grid (coarse to fine). Coarse grids are fast but less accurate
   (the all-PLA deflection differed by about 15 % between 1500 and 3000 cells).
3. Optional, section **Printing** in the same step:
   - **Printed skin stays \<keep material\>:** the walls from Properties (perimeters ×
     line width) are fixed to the material kept at supports and loads, so the other
     materials sit inside the part, not on its outside.
   - **Layer adhesion:** adds tension across the printed layers (σzz, z = build
     direction) to the failure index, using each material's interlayer strength
     (`strengthZ` in the material library). Where two different materials meet along z,
     the interface is weaker: **Bond between different materials** (% of the weaker
     material, test value 60).
4. Run. The result appears in the viewport (one colour per material) with a table
   comparing the optimized design with each single-material part. If a single
   material is better, the optimizer returns that one. In the **Mesh** view every
   voxel cell of the analysis grid is coloured by its material, also in the section.

Settings are stored per browser and inside saved projects (older projects still
open unchanged).

### Fusion import

Load the `.sdz` and the matching `.step` together (top bar or drop both files).
Face matching uses plane/cylinder geometry. Check the imported supports and forces
in step 2 before running anything. Tested with one sample file only.

## AI assistant sets the loads (MCP)

An MCP server in [`mcp/`](mcp/README.md) lets an AI assistant read the model's faces and
place supports, forces, pressures and moments through the running app (local only,
opt-in switch in the Loads step). See [mcp/README.md](mcp/README.md).
The tool `get_viewport` returns annotated views (loads, face ids, scale bar, result legend) for the assistant.
All load kinds (fixed, frictionless, displacement, cylindrical, elastic, force, pressure, bearing, moment, acceleration, point mass), materials, layer height / print settings and the multi-material optimization are available as tools too.

## Known limits

- **Test values.** Material data (including TPU 95A) are placeholders. Replace them
  with measured values in ⚙ Settings.
- **Layer adhesion model.** Interlayer strength and bond factor are simple,
  unvalidated assumptions (a quadratic failure index in σvm and tension across
  layers, plus a bond reduction between different materials in z-neighbour cells).
  There are no fibre paths and no anisotropic (fibre-reinforced) material model.
  The Mesh view colours by the material of the coarse run grid, not by a separate fine design.
- **Often no useful mixed design.** In force-controlled load cases a stiff single
  material usually wins. A clear advantage appeared only with imposed deformation
  (e.g. a short TPU hinge in series with a stiff spring); displacement-controlled
  and multi-load cases are not implemented.
- **Speed.** A multi-material run on the sample part (3000 cells, 4 threads) took about 80 s. Large parts and fine grids are slow; the infill optimization needs minutes.
- **Linear elastic.** Soft materials at large strain are approximate.
- **No multi-material 3MF export** for slicers yet.
- Only tested on Linux/Chromium; Windows start steps are untested.

## Repo layout

```
crates/filasim-core    Rust engine (voxel FEM, multigrid, SIMP, and in this fork:
                       materials.rs, threshold.rs, mmopt.rs, mmgen.rs)
crates/filasim-wasm    wasm-bindgen API (mm_run, mm_region_* added); also an rlib for the native driver
crates/filasim-native  headless multi-core driver: JSON job -> optimize -> fine STL / STEP (see its README)
web/                   Vite + React + three.js app
web/src/engine/sdz/    .sdz reader (ZIP + ACIS faces) and face matching
web/src/mm/            multi-material settings and types
web/src/bridge/        app side of the MCP bridge (AI sets loads)
mcp/                   MCP server (stdio <-> local WebSocket <-> app)
web/src/ui/MultiMaterial.tsx   material mix and Optimize-step UI
docs/                  theory and verification manuals (upstream) + notes
```

## Development

```sh
cargo test -p filasim-core                      # incl. multi-material tests
cd web && npm run wasm:st                       # rebuild WASM (needs Rust + wasm-pack)
cd web && npm run build:st                      # production build
cd web && npm run check:sdz                     # .sdz import check
```

`web/src/wasm/` is tracked in this fork. After `wasm:st` it shows up as changed;
commit it if you changed Rust code.

## License

**AGPL-3.0-only**, see [LICENSE](LICENSE). This is a modified version of filaSim by
CNC Kitchen. If you distribute it or offer it over a network, the complete source
must be available under the same terms. Commercial use inside closed-source
software requires an exception from the original author, see
[COMMERCIAL.md](COMMERCIAL.md). Do not use the "filaSim" name for a public fork.
