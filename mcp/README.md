# filaSim MCP server — an AI places the supports and loads

Lets an AI assistant (Claude Desktop, Claude Code, any MCP client) drive the whole
filaSim pipeline: **import a model (and a Fusion load case), set supports, forces,
pressures and moments, verify with an analysis, optimize the infill, export** — and
get the **stiffness values** back as plain numbers. It cannot change any other
setting of the app.

```
AI client <-- stdio (MCP) --> filasim-mcp <-- ws://127.0.0.1:8765 --> filaSim (browser)
```

The server listens **only on 127.0.0.1**. The app connects *out* to it, and only when
you switch the option on. Browser connections from other websites are refused
(origin check: only `localhost` / `127.0.0.1`).

## Setup

```bash
cd mcp && npm install
```

Register it with your client, for example Claude Code:

```bash
claude mcp add filasim -- node /ABSOLUTE/PATH/TO/smartMaterialGenerator/mcp/server.mjs
```

or in a `.mcp.json` / Claude Desktop config:

```json
{
  "mcpServers": {
    "filasim": {
      "command": "node",
      "args": ["/ABSOLUTE/PATH/TO/smartMaterialGenerator/mcp/server.mjs"],
      "env": { "FILASIM_PORT": "8765" }
    }
  }
}
```

Then, in the app (`npm run dev` in `web/`): step **2 · Loads** → card **KI-Assistent
(MCP)** → tick *KI darf Lager und Lasten setzen*. The card shows "verbunden" once the
client has started the server. (Alternative: open the app with `?agent=8765`.)
The port is remembered in the browser.

## Tools

| Tool | What it does |
|---|---|
| `get_model` | bounding box, size, units (mm, N, MPa, N·mm; Z = build direction), loads already set |
| `list_faces` | faces with id, type, area, centroid, outward normal, bbox, radius; filters `type`, `minAreaMm2`, `normalNear`, `near`, `limit` |
| `add_support` | `fixed`, `frictionless` or `displacement` (axes + prescribed values) |
| `add_force` | `force` [Fx,Fy,Fz] N, or `direction` (vector / `into_surface` / `out_of_surface`) + `magnitudeN` |
| `add_pressure` | MPa, positive pushes onto the surface |
| `add_moment` | [Mx,My,Mz] N·mm |
| `list_loads` / `remove_load` / `clear_loads` | inspect and edit |
| `check_setup` | supports and loads present, net force, warnings (no support, implausible magnitude) |
| `import_model` | load a `.stl`, `.3mf`, `.step`/`.stp` or `.filasim` file from this computer |
| `import_load_case` | apply a Fusion `.sdz` (supports, forces, moments, material) to the loaded STEP |
| `run_analysis` | verify the setup with a static solve; returns the stiffness report (below) |
| `run_optimization` | optimize infill/shape for the loads and verify it; returns mass, levels, stiffness vs. solid/uniform |
| `get_stiffness` | the stiffness report of the solution currently in the app, no new solve |
| `get_viewport` | annotated picture of the 3D view (see below) |
| `export` | `project` (model + **all loads/supports**, load steps, settings), `project_with_results`, `slicer_3mf`, `shape_stl`, `modifiers_zip` → file in the export folder |
| `run_pipeline` | all of the above in one call; writes the files and a JSON report |

### Stiffness values (what the AI reads)

Every analysis/optimization returns, per load: applied force/moment, mean and peak
displacement at the load, the work `W = Σ f·u` it does, and

> **stiffness = |F|² / W** in N/mm (moment loads: |M|² / W in N·mm/rad)

For a single force this is exactly F/δ along the load; higher means stiffer. In
addition: `complianceNmm` (2 × strain energy, lower = stiffer), `maxDisplacementMm`,
support reactions and a force-balance check (`equilibrium.ok`), solver convergence,
and a `summary` list with one plain-English line per load. An optimization also
reports `stiffnessVsSolid` (1 = as stiff as the solid part) and
`gainVsUniformEqualWeight` (0.25 = 25 % stiffer than uniform infill of equal weight).

### One-call pipeline

```json
{
  "modelPath": "/path/part.step",
  "loadCasePath": "/path/study.sdz",
  "analysis": { "asPrinted": true, "infillPct": 30 },
  "optimize": { "budgetPct": 30 },
  "exports": ["project", "slicer_3mf"]
}
```

Instead of (or after) a Fusion case, `loads` can be given with faces picked by
geometry, because face ids are unknown before the import:

```json
"loads": [
  { "kind": "fixed", "select": { "normalNear": { "direction": [0, 0, -1] } } },
  { "kind": "force", "select": { "normalNear": { "direction": [0, 0, 1] } },
    "direction": "into_surface", "magnitudeN": 40 }
]
```

The first failing step stops the run; the partial results and the failed step are
returned. Files and `<name>_report.json` (all loads, setup check, stiffness values)
land in the export folder.

Example request: *"Clamp the bottom face and push 40 N onto the top face."* The
assistant calls `get_model`, `list_faces` (normalNear ±Z), `add_support`,
`add_force`, `check_setup`.

## Notes and limits

- Faces are the STEP faces (or surface patches for STL/3MF). Picking the right face
  from geometry alone can be ambiguous — the assistant should check the result with
  `list_loads` / `check_setup`, and you see every load in the viewport.
- The app asks nothing before applying a tool call; loads appear immediately and mark
  the results stale like any manual edit. `clear_loads` removes **all** entries,
  including ones you set by hand.
- One app tab is connected at a time (the newest wins).
- Long steps (import, analysis, optimization, export) report progress about every 4 s
  and only time out when the app goes silent for `FILASIM_SILENCE_MS` (2 min).
  Optimizing a large part can take hours; the MCP client must allow long calls.
- Files: imports accept only .stl/.3mf/.step/.stp/.filasim/.sdz up to 300 MB (optionally
  restricted to `FILASIM_IMPORT_DIRS`); exports are written only into the export folder
  `FILASIM_EXPORT_DIR` (default `~/filasim-exports`), file names are sanitized.
- Multi-step load cases: the report covers the solution currently in the app.
- Environment: `FILASIM_PORT` (default 8765), `FILASIM_TIMEOUT_MS` (30000),
  `FILASIM_ALLOWED_ORIGINS` (extra comma-separated origins, e.g. a non-local host).
- Tests: `npm test` (server with a simulated app) and, with the app running,
  `node web/scripts/e2e-agent.mjs <app-url>` (loads) and
  `OPT=1 node web/scripts/e2e-pipeline.mjs <app-url> <model.step> <case.sdz>` (whole pipeline).


## Viewport for the assistant (`get_viewport`)

Returns an image content block plus a JSON block. Arguments (all optional):
`view` (`current`, `iso`, `front`, `back`, `top`, `bottom`, `left`, `right`, `sheet` = iso/front/top/right in one image),
`mode` (`setup`, `result`, ...), `field` (`u`, `vm`, `sf`, ... ; needs a result in the app),
`loads` (draw markers, default true), `faceLabels` (face ids from `list_faces`, largest 60 faces, front-facing only),
`maxDim` (longest image side in px), `format` (`jpeg`, `png`).

What is drawn: numbered discs per load (blue = support, orange = force/bearing with arrow,
violet = pressure, green = moment), an axes triad, a scale bar in mm, and a colour legend with
numeric range for result fields. The JSON block lists the markers (number, name, kind), the legend text,
and per view `mmPerPixel`, the viewing direction and the screen axes in model coordinates, so pixel
positions can be converted to mm.

Notes: `mode`/`field` change the visible view in the app; the camera is restored afterwards.
Face labels overlap in views that look along thin parts (front/right); use `top` or `iso` for labelled faces.
The support marker sits at the centroid of its faces and can lie outside the material for ring-shaped faces.
