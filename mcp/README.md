# filaSim MCP server — an AI places the supports and loads

Lets an AI assistant (Claude Desktop, Claude Code, any MCP client) read the faces of
the model loaded in filaSim and set **supports, forces, pressures and moments** on
them. It does nothing else: it cannot start an optimization, export, or change any
other setting.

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
- Environment: `FILASIM_PORT` (default 8765), `FILASIM_TIMEOUT_MS` (30000),
  `FILASIM_ALLOWED_ORIGINS` (extra comma-separated origins, e.g. a non-local host).
- Tests: `npm test` (server with a simulated app) and
  `node web/scripts/e2e-agent.mjs <app-url>` (real app + real MCP client).
