# smartMaterialGenerator

**Puts material where a 3D-printed part needs it.**

[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0--only-1877c0)](LICENSE)
![Status: experimental](https://img.shields.io/badge/status-experimental-c2185b)

You load a part and say where it is held and where it is loaded. The program calculates how the
printed part deforms and how close it is to breaking. Then it finds a better infill, a lighter
shape or a mix of materials. It runs in the browser on your own computer.

![The app after an analysis of the sample hook: loads and settings on the left, the deformed part in colour in the middle, deflection, safety factor and mass on the right](docs/images/app.png)

> [!IMPORTANT]
> smartMaterialGenerator is a **modified version of [filaSim](https://github.com/CNCKitchen/filaSim)**
> by Stefan Hermann (CNC Kitchen), changed since November 2026. The engine and most of the app are
> his work. CNC Kitchen does not make, review or support this version. See [NOTICE.md](NOTICE.md).

## What it does

| | From filaSim | Added here |
|---|---|---|
| **Analysis** | deflection, stress and safety factor of the part as printed, with walls, infill and layers | walls that only push, separate check of a finished part |
| **Optimization** | infill density by region, new shape | several materials in one part, sharper and lighter shapes |
| **Input** | STL, 3MF, STEP | load cases from Fusion simulations (`.sdz`) |
| **Output** | 3MF for OrcaSlicer, Bambu Studio and PrusaSlicer, STL | STEP |
| **Use** | app in the browser | AI assistants through [MCP](mcp/README.md), [program without a window](crates/filasim-native/README.md) |

[VAD](https://github.com/lorenzpy/VAD) uses the program without a window to optimize its parts.

## Start it

You need [Node.js](https://nodejs.org) 22 or newer. The calculation modules are already built.

```sh
git clone https://github.com/lorenzpy/smartMaterialGenerator.git
cd smartMaterialGenerator/web
npm install
npm run dev
```

Open http://localhost:5173. A sample part with loads is ready to try. If the app does not start, use
`npm run dev:st`, which calculates on one processor core only. On Windows, clone with
`git clone -c core.autocrlf=false ...`.

## Work with it

1. **Model:** open a STEP, STL or 3MF file. For a Fusion load case, open the `.sdz` file together
   with its STEP file, then check the supports and forces it brought along.
2. **Loads:** click surfaces and set supports, forces, pressures or moments.
3. **Properties:** choose material, walls and infill. Add more materials here for a mix.
4. **Analyze:** see deflection, stress and safety factor.
5. **Optimize:** choose infill, shape or material mix. An isotropic material such as aluminium offers only shape.
6. **Export:** save the result for the slicer or for CAD.

Projects are saved as `.smg`. Projects from filaSim (`.filasim`) open as well.

## Know the limits

- **Not a proof of strength.** Do not use it for parts whose failure could hurt someone.
- **Material values are test values.** Enter measured values in the settings before you rely on a number.
- **Linear calculation.** Results for soft materials with large deformation are rough.
- **A material mix often does not help.** Under given forces, one stiff material usually wins.
  There is no slicer export for a mix yet.
- **Little tested.** The app was tested on Linux with Chromium, the Fusion import with one file.

## Develop it

```sh
cargo test --release --workspace         # engine and program without a window
node smoke-wasm.mjs                      # whole path through the browser module
cd web && npm run build                  # the app as a static website
npm run wasm:st && npm run wasm:mt       # rebuild the browser modules after a change in crates/
```

| Folder | Content |
|---|---|
| `crates/` | engine in Rust, browser module, program without a window |
| `web/` | the app (React, three.js) |
| `mcp/` | connection for AI assistants |
| `docs/` | [theory and verification manuals](docs/README.md) of filaSim, [hosting](docs/deploy.md) |

The folders in `crates/` keep their filaSim names, so that updates from there can still be merged.
See [CONTRIBUTING.md](CONTRIBUTING.md) and the [changelog](CHANGELOG.md).

## License

**GNU AGPL-3.0-only**, see [LICENSE](LICENSE). It comes without any warranty.

- You may use, change and share it, also commercially.
- If you pass it on or let others use it over a network, you must offer them the complete source
  code of your version under the same license and keep the notices.
- Original: Copyright (C) 2026 Stefan Hermann (CNC Kitchen). Changes: Copyright (C) 2026-2027 the
  smartMaterialGenerator contributors.
- "filaSim" is a trademark of CNC Kitchen. It appears here only to name the origin.

Parts by others and their licenses are listed in [NOTICE.md](NOTICE.md) and
[THIRD-PARTY-LICENSES.txt](web/public/THIRD-PARTY-LICENSES.txt).
