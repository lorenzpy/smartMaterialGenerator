# Notice

## Origin

smartMaterialGenerator is a **modified version of [filaSim](https://github.com/CNCKitchen/filaSim)**
(formerly "Smart Infill Generator"), version 0.2.0, commit `011106f`.

- Original: Copyright (C) 2026 Stefan Hermann (CNC Kitchen)
- Changes: Copyright (C) 2026-2027 the smartMaterialGenerator contributors

Both are licensed under the [GNU AGPL-3.0-only](LICENSE), without any warranty.

## Changes

Modified since November 2026. Every changed source file says so below its copyright line, with
the date of its first change. The full record is the git history after commit `011106f`:
`git diff 011106f`. In short:

- optimization with several materials, import of Fusion load cases, MCP server for AI assistants
- headless program `filasim-native` with shape optimization, STEP export and a check mode
- changed solver, safety factor and boundary cells
- own name, own start and about page; the donation links and the imprint of CNC Kitchen are removed

Files without the line "Modified since" and without "New file" are unchanged from filaSim, except
files that cannot carry a comment (`package.json`, `Cargo.lock`, images, test data). The
documents in `docs/`, `DESIGN.md` and `PHASE1_RESULTS.md` mostly describe filaSim and keep its name.

## Names

"filaSim" and the logo of CNC Kitchen are trademarks of CNC Kitchen and are not covered by the
AGPL. This project uses the name only to say where the code comes from. Names inside the code
(`filasim-core`, `filasim-native`, the old file ending `.filasim`) stay so that saved projects,
other programs and updates from filaSim keep working. This project is **not affiliated with,
endorsed by or supported by CNC Kitchen**.

## Parts by others

| Part | Origin | License |
|---|---|---|
| `meshstep` (STEP import) | CNC Kitchen, [source](https://github.com/CNCKitchen/meshStep) | AGPL-3.0-only |
| other Rust crates and npm packages | see [THIRD-PARTY-LICENSES.txt](web/public/THIRD-PARTY-LICENSES.txt) | MIT, Apache-2.0 and others |
| `web/public/coi-serviceworker.js` | Guido Zuidhof, changed by CNC Kitchen | MIT |
| fonts Barlow, Barlow Semi Condensed, B612 Mono | the Barlow and B612 project authors | SIL OFL 1.1, texts in `web/public/fonts` |
| sample hook (`CNCKTestHook.*`, `hook5 v3.*`), `Cube.3mf` | CNC Kitchen, part of the filaSim repository | AGPL-3.0-only |
| `3dbenchy.stl` (test part) | Creative Tools / NTI Group | public domain [since February 2025](https://www.nti-group.com/home/news/3dbenchy/) |

## Calibration data

The built-in curves of stiffness against density come with the AGPL source code of filaSim 0.2.0.
CNC Kitchen licenses measured data from its "verified materials program" separately and not under
the AGPL. To our knowledge no data from that program is included here. All other material values
are test values.

## Prebuilt files

`web/src/wasm` and `web/public/wasm-mt` are built from the Rust code in this repository with
`npm run wasm:st` and `npm run wasm:mt` in `web/`.
