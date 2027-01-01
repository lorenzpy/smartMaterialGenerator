# Contributing

Thanks for your interest! Two ground rules.

## 1. License of contributions

Contributions come in under the license of the project, **AGPL-3.0-only**. You keep your
copyright. Send only what you wrote yourself or may pass on under this license, and say
where it comes from. There is no contributor agreement.

Changes that would also help filaSim are best sent to
[CNC Kitchen](https://github.com/CNCKitchen/filaSim) directly. That project asks for its own
contributor agreement; a contribution here does not grant CNC Kitchen or anyone else rights
beyond the AGPL.

## 2. Licenses of dependencies

Every new dependency (Rust crate, npm package or copied code) is checked before it goes in.
Allowed are MIT, Apache-2.0, BSD-2/3-Clause, ISC, Zlib, CC0-1.0, MPL-2.0 and Unicode-3.0.
GPL-3.0, LGPL-3.0 and AGPL-3.0 code fits the license as well, but ask first. Not allowed:
code without a license or of unknown origin, "non-commercial" licenses, SSPL, BUSL.

After a change of dependencies, run `node scripts/third-party-licenses.mjs`. It rewrites
`web/public/THIRD-PARTY-LICENSES.txt` and stops at a license it does not know.

Changed a file that comes from filaSim? It needs the line `Modified since <date> for
smartMaterialGenerator, see NOTICE.md` below its copyright line. That line stays as it is.

Checking: `cargo deny check licenses` (allowlist in [deny.toml](deny.toml))
for Rust; `npx license-checker --excludePrivatePackages --onlyAllow "..."`
for npm (exact allowlist in the workflow). Both run on every pull
request via [.github/workflows/license-check.yml](.github/workflows/license-check.yml).
Note: cargo-deny does not build on the stock `windows-gnu` toolchain (same
windows-sys/raw-dylib issue as truck) — rely on CI, or install it on a
machine with the MSVC toolchain.

## Practicalities

- Engine work: `cargo test -p filasim-core` must stay green (validation tests
  compare against analytic solutions — treat tolerance changes as red flags).
- Full pipeline: `wasm-pack build crates/filasim-wasm --target web --out-dir
  ../../web/src/wasm && node smoke-wasm.mjs`.
- Web: `cd web && npm run build` (tsc strict + vite).
- New source files carry the SPDX header:
  `// SPDX-License-Identifier: AGPL-3.0-only`

## Profiling the solver

Run the native release benchmark from the repository root.

```sh
cargo run --release -p filasim-core --bin solvebench -- beam hook benchy --cells 100000 --profile-vcycle
```

The table reports mean milliseconds per V-cycle during the actual MGCG solve.
Level 0 is finest. Each row excludes time in child levels, so the rows add
up to one average cycle. The residual column includes the stiffness multiply
and subtraction. The last row measures coarse PCG, followed by its mean and
maximum iteration counts and the number of cycles that exhausted the budget.
The cycle timer excludes the outer CG work, hierarchy setup and voxelization.

Use `--profile` for isolated operator and preconditioner timings. For before
and after comparisons, omit both profiling flags, hold `RAYON_NUM_THREADS`
and the cell targets fixed, and repeat the runs. Compare iterations and
displacement alongside elapsed time. Check physics outputs with
`cargo run --release -p filasim-core --bin regbench -- --check crates/filasim-core/tests/regbench-baseline.tsv`.

For a quick single-threaded WASM comparison, build the raw module and run
the solid and sparse shell fixtures under Node. The script warms up the
solver and prints the full displacement ratio and peak displacement.

```sh
cargo build --release -p filasim-wasm --target wasm32-unknown-unknown
node wasm-bench.js --quick
```

### Threaded Chromium benchmark

With the web dependencies and Playwright Chromium installed, run from
`web/`. Rebuild the threaded package after every solver change.

```sh
npm run wasm:mt
npm run bench:browser -- --threads 1,2,4,8,16 --cells 100000,300000,1000000
npm run bench:browser -- --threads 8 --cells 100000 --repeat 3 --workflows
npm run bench:browser -- --voxel hook --threads 8 --cells 100000 --repeat 3
npm run bench:browser -- --voxel benchy --threads 8 --cells 30000 --repeat 3
```

Each JSON line records a fresh Chromium page and worker running the threaded
WASM Model API. A separate 10k-cell solve warms the module before a 40 × 10 ×
10 mm STL cantilever is clamped at one end and loaded with 40 N at the other.
Even one thread uses the shared-memory module. `--module DIR` selects a
previously saved threaded package including its snippets directory.

Use `--voxel hook` or `--voxel benchy` to time just import and voxelization
of the repository STLs. The worker fetches the fixture before starting the
import timer. These runs report the resulting solid count and grid spacing
and skip static, modal and optimization work.

The `ms` fields measure STL import, voxelization, assembly and constraint
checks, static solve and von Mises recovery. Add `--workflows` for one solid
mode and a 35% infill optimization on the same model. Setup, rendering and
worker messaging are outside the timers. `wasmMiB` is the high-water mark
of allocated WASM linear memory including warmup, allocator slack and thread
stacks. It excludes browser and JavaScript allocations. Compare iterations,
residuals, peak displacement, stress and optional workflow results alongside
the times. Use repeated trials on an otherwise idle machine for timing claims.
