# Contributing

Thanks for your interest! Two ground rules keep this project sustainable —
please read them before opening a PR.

## 1. Contributor License Agreement (CLA)

This project is dual-licensed: open source under AGPL-3.0-only for everyone,
with commercial exceptions sold to companies that want to embed it in
proprietary software (see [COMMERCIAL.md](COMMERCIAL.md)). That model only
works if the project owner holds the licensing rights to the whole codebase.

Therefore every contribution requires agreeing to the CLA: you keep the
copyright to your contribution, but you grant the project owner a perpetual,
irrevocable, worldwide right to license your contribution under any terms,
including proprietary ones. By submitting a pull request you confirm:

> I have the right to submit this contribution, and I grant Stefan Hermann
> (CNC Kitchen) a perpetual, worldwide, non-exclusive, irrevocable,
> royalty-free license to use, modify, sublicense, and relicense my
> contribution under licenses of his choosing, including the AGPL-3.0-only
> and commercial licenses.

We're transparent about why: without this, a single outside patch would
legally block the commercial-exception model that funds development.

## 2. Dependency license policy (CRITICAL — checked on every PR)

The dual-licensing model collapses if the core ever contains third-party
copyleft code we don't own: we cannot sell a commercial exception covering
someone else's (A)GPL code. **Every new dependency — Rust crate, npm
package, or vendored snippet — must be license-vetted before it lands.**

Allowed in the core (engine crates + web app):

- MIT, Apache-2.0 (incl. LLVM exception), BSD-2/3-Clause, ISC, Zlib,
  CC0-1.0, Unicode-3.0 / Unicode-DFS-2016
- MPL-2.0 (file-level copyleft — acceptable for commercial licensees)

**Never** in the core, regardless of how useful:

- GPL (any version), LGPL (everything here links statically — wasm/Rust),
  AGPL code we don't own, SSPL, BSL/FSL, "non-commercial" (CC-BY-NC etc.),
  JSON license, unlicensed/no-license code, and copy-pasted code of unknown
  origin (Stack Overflow snippets are CC BY-SA — do not paste them).

If a copyleft component is ever genuinely needed, the options are: isolate
it behind a process/network boundary as an optional component, buy a
commercial license for it, or write our own. Ask first.

First-party exception: our own AGPL packages are fine — same copyright
holder, same CLA, relicensable under the same commercial exception. Today
that is `meshstep` (the STEP importer), excluded by exact version in the npm
job. Bumping it fails CI once by design: re-confirm it is still ours, then
update the exclusion.

Checking: `cargo deny check licenses` (allowlist in [deny.toml](deny.toml))
for Rust; `npx license-checker --excludePrivatePackages --onlyAllow "..."`
for npm (exact allowlist in the workflow). CI enforces both on every PR and
push via [.github/workflows/license-check.yml](.github/workflows/license-check.yml).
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
