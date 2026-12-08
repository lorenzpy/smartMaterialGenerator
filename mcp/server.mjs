#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-only
// filaSim MCP server: lets an AI assistant place supports and loads in the
// running filaSim app.
//
//   AI client  <--stdio (MCP)-->  this process  <--ws://127.0.0.1:PORT-->  filaSim in the browser
//
// The app connects OUT to this process (switch "KI-Assistent (MCP)" on in the
// Loads step). Only loopback is listened on. stdout belongs to the MCP
// protocol, so every log line goes to stderr.
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import { WebSocketServer } from "ws";
import { z } from "zod";

const PORT = Number(process.env.FILASIM_PORT ?? 8765);
const TIMEOUT_MS = Number(process.env.FILASIM_TIMEOUT_MS ?? 30000);
const EXTRA_ORIGINS = (process.env.FILASIM_ALLOWED_ORIGINS ?? "").split(",").map((s) => s.trim()).filter(Boolean);
const log = (...a) => console.error("[filasim-mcp]", ...a);

// ---- bridge to the app ------------------------------------------------------
let app = null; // the one connected browser tab
let nextId = 1;
const pending = new Map();

function originAllowed(origin) {
  if (!origin) return true; // non-browser local client
  if (EXTRA_ORIGINS.includes(origin)) return true;
  try {
    const h = new URL(origin).hostname;
    return h === "localhost" || h === "127.0.0.1" || h === "[::1]" || h === "::1";
  } catch {
    return false;
  }
}

export function startBridge(port = PORT) {
  const wss = new WebSocketServer({
    host: "127.0.0.1",
    port,
    verifyClient: (info) => originAllowed(info.origin),
  });
  wss.on("connection", (ws) => {
    ws.on("message", (raw) => {
      let msg;
      try {
        msg = JSON.parse(String(raw));
      } catch {
        return;
      }
      if (msg.hello === "filasim") {
        if (app && app !== ws) app.close(); // newest tab wins
        app = ws;
        log("app connected");
        return;
      }
      const p = pending.get(msg.id);
      if (!p) return;
      pending.delete(msg.id);
      clearTimeout(p.timer);
      if (msg.error !== undefined) p.reject(new Error(String(msg.error)));
      else p.resolve(msg.result);
    });
    ws.on("close", () => {
      if (app === ws) {
        app = null;
        log("app disconnected");
        for (const [id, p] of pending) {
          clearTimeout(p.timer);
          p.reject(new Error("The filaSim app disconnected."));
          pending.delete(id);
        }
      }
    });
  });
  wss.on("error", (e) => log("bridge error:", e.message));
  return wss;
}

export function callApp(method, params = {}) {
  if (!app || app.readyState !== 1) {
    return Promise.reject(
      new Error(
        `filaSim is not connected. Open the app, go to the Loads step and switch on "KI-Assistent (MCP)" (port ${PORT}), then retry.`
      )
    );
  }
  const id = nextId++;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`The app did not answer "${method}" within ${TIMEOUT_MS / 1000} s.`));
    }, TIMEOUT_MS);
    pending.set(id, { resolve, reject, timer });
    app.send(JSON.stringify({ id, method, params }));
  });
}

// ---- MCP tools --------------------------------------------------------------
const vec3 = z.tuple([z.number(), z.number(), z.number()]);
const faces = z.array(z.number().int().nonnegative()).min(1).describe("Face ids from list_faces");
const name = z.string().max(80).optional().describe("Optional label shown in the app");

const asText = (v) => ({ content: [{ type: "text", text: JSON.stringify(v, null, 2) }] });
const asError = (e) => ({ isError: true, content: [{ type: "text", text: e instanceof Error ? e.message : String(e) }] });
const tool = (method, build = (a) => a) => async (args) => {
  try {
    return asText(await callApp(method, build(args)));
  } catch (e) {
    return asError(e);
  }
};

export function buildServer() {
  const server = new McpServer({ name: "filasim", version: "0.1.0" });

  server.registerTool(
    "get_model",
    {
      description:
        "Describe the model loaded in filaSim: bounding box, size, units (mm, N, MPa, N·mm), triangle count, number of loads already set. Z is the build direction. Call this first.",
      inputSchema: {},
    },
    tool("get_model")
  );

  server.registerTool(
    "list_faces",
    {
      description:
        "List selectable faces of the model with id, type (plane/cylinder/…), area, centroid, outward normal, bounding box and (cylinders) radius. Coordinates are in mm in the app's world frame. Filter to find the faces a load case refers to, e.g. the bottom plane (normalNear [0,0,-1]) or a hole (type cylinder, near a point). Largest faces first.",
      inputSchema: {
        type: z.string().optional().describe('Face type, e.g. "plane", "cylinder"'),
        minAreaMm2: z.number().nonnegative().optional(),
        normalNear: z
          .object({ direction: vec3, toleranceDeg: z.number().min(0).max(90).optional() })
          .optional()
          .describe("Faces whose outward normal points roughly this way (default tolerance 15°)"),
        near: z
          .object({ point: vec3, radiusMm: z.number().positive() })
          .optional()
          .describe("Faces whose centroid lies within radiusMm of point"),
        limit: z.number().int().min(1).max(500).optional().describe("Default 100"),
      },
    },
    tool("list_faces")
  );

  server.registerTool(
    "add_support",
    {
      description:
        'Add a support on faces. kind "fixed" locks all motion; "frictionless" blocks only motion normal to the surface; "displacement" holds chosen global axes (axes [x,y,z]) at prescribed values (disp, mm). A part needs at least one support.',
      inputSchema: {
        faces,
        kind: z.enum(["fixed", "frictionless", "displacement"]),
        axes: z.tuple([z.boolean(), z.boolean(), z.boolean()]).optional().describe("displacement only; default [false,false,true]"),
        disp: vec3.optional().describe("displacement only; mm, default 0"),
        name,
      },
    },
    tool("add_load", (a) => a)
  );

  server.registerTool(
    "add_force",
    {
      description:
        'Add a force (N) spread over faces. Give either "force" [Fx,Fy,Fz], or "direction" plus "magnitudeN". direction is a vector in world coordinates or "into_surface" / "out_of_surface" (relative to the faces\' outward normal). Positive magnitude only; the sign is in the direction.',
      inputSchema: {
        faces,
        force: vec3.optional().describe("Force vector in N"),
        direction: z.union([vec3, z.enum(["into_surface", "out_of_surface"])]).optional(),
        magnitudeN: z.number().positive().optional(),
        name,
      },
    },
    tool("add_load", (a) => ({ ...a, kind: "force" }))
  );

  server.registerTool(
    "add_pressure",
    {
      description: "Add a pressure (MPa) on faces. Positive pushes onto the surface (acts against the outward normal).",
      inputSchema: { faces, pressureMpa: z.number().refine((x) => x !== 0, "must be non-zero"), name },
    },
    tool("add_load", (a) => ({ ...a, kind: "pressure" }))
  );

  server.registerTool(
    "add_moment",
    {
      description: "Add a moment (couple) in N·mm as a vector [Mx,My,Mz] (right-hand rule) distributed over faces.",
      inputSchema: { faces, momentNmm: vec3, name },
    },
    tool("add_load", (a) => ({ ...a, kind: "moment" }))
  );

  server.registerTool(
    "list_loads",
    { description: "List all supports and loads currently set in the app, with ids, faces and values.", inputSchema: {} },
    tool("list_loads")
  );

  server.registerTool(
    "remove_load",
    { description: "Remove one support or load by id (see list_loads).", inputSchema: { id: z.string() } },
    tool("remove_load")
  );

  server.registerTool(
    "clear_loads",
    { description: "Remove ALL supports and loads. Ask the user first if they set any by hand.", inputSchema: {} },
    tool("clear_loads")
  );

  server.registerTool(
    "check_setup",
    {
      description:
        "Sanity-check the setup: counts supports and loads, net applied force, warnings such as missing supports or implausible magnitudes. Run before telling the user the load case is ready.",
      inputSchema: {},
    },
    tool("check_setup")
  );

  return server;
}

// ---- main -------------------------------------------------------------------
if (import.meta.url === `file://${process.argv[1]}` || process.argv[1]?.endsWith("server.mjs")) {
  startBridge();
  log(`bridge listening on ws://127.0.0.1:${PORT}`);
  const server = buildServer();
  await server.connect(new StdioServerTransport());
  log("MCP server ready (stdio)");
}
