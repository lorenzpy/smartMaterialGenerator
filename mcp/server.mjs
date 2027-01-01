#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-only
// smartMaterialGenerator MCP server: lets an AI assistant place supports and loads in the
// running smartMaterialGenerator app.
//
//   AI client  <--stdio (MCP)-->  this process  <--ws://127.0.0.1:PORT-->  smartMaterialGenerator in the browser
//
// The app connects OUT to this process (switch "KI-Assistent (MCP)" on in the
// Loads step). Only loopback is listened on. stdout belongs to the MCP
// protocol, so every log line goes to stderr.
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import { WebSocketServer } from "ws";
import { z } from "zod";
import { promises as fs } from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";

/** Setting SMG_<name>; FILASIM_<name> from earlier versions still works. */
const env = (name) => process.env[`SMG_${name}`] ?? process.env[`FILASIM_${name}`];
const PORT = Number(env("PORT") ?? 8765);
const TIMEOUT_MS = Number(env("TIMEOUT_MS") ?? 30000);
// Long steps report progress every few seconds; they only time out when the app goes silent.
const SILENCE_MS = Number(env("SILENCE_MS") ?? 120000);
const EXPORT_DIR = path.resolve(env("EXPORT_DIR") ?? path.join(os.homedir(), "smartmaterialgenerator-exports"));
const IMPORT_DIRS = (env("IMPORT_DIRS") ?? "").split(path.delimiter).map((d) => d.trim()).filter(Boolean).map((d) => path.resolve(d));
const MAX_IMPORT_BYTES = 300 * 1024 * 1024;
const EXTRA_ORIGINS = (env("ALLOWED_ORIGINS") ?? "").split(",").map((s) => s.trim()).filter(Boolean);
const log = (...a) => console.error("[smartmaterialgenerator-mcp]", ...a);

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
    maxPayload: 1024 * 1024 * 1024,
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
      if (msg.hello === "smartmaterialgenerator" || msg.hello === "filasim") {
        if (app && app !== ws) app.close(); // newest tab wins
        app = ws;
        log("app connected");
        return;
      }
      const p = pending.get(msg.id);
      if (!p) return;
      if (msg.progress !== undefined) {
        p.arm(); // the app is alive and working: restart the silence timer
        p.onProgress?.(String(msg.progress));
        return;
      }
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
          p.reject(new Error("The smartMaterialGenerator app disconnected."));
          pending.delete(id);
        }
      }
    });
  });
  wss.on("error", (e) => log("bridge error:", e.message));
  return wss;
}

export function callApp(method, params = {}, { silenceMs = TIMEOUT_MS, onProgress } = {}) {
  if (!app || app.readyState !== 1) {
    return Promise.reject(
      new Error(
        `smartMaterialGenerator is not connected. Open the app, go to the Loads step and switch on "KI-Assistent (MCP)" (port ${PORT}), then retry.`
      )
    );
  }
  const id = nextId++;
  return new Promise((resolve, reject) => {
    const entry = { resolve, reject, onProgress, timer: undefined, arm: undefined };
    entry.arm = () => {
      clearTimeout(entry.timer);
      entry.timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`The app did not answer "${method}" (no sign of life for ${Math.round(silenceMs / 1000)} s).`));
      }, silenceMs);
    };
    entry.arm();
    pending.set(id, entry);
    app.send(JSON.stringify({ id, method, params }));
  });
}

// ---- MCP tools --------------------------------------------------------------
const vec3 = z.tuple([z.number(), z.number(), z.number()]);
const faces = z.array(z.number().int().nonnegative()).min(1).describe("Face ids from list_faces");
const name = z.string().max(80).optional().describe("Optional label shown in the app");

const asText = (v) => ({ content: [{ type: "text", text: JSON.stringify(v, null, 2) }] });
const asError = (e) => ({ isError: true, content: [{ type: "text", text: e instanceof Error ? e.message : String(e) }] });
// Forward MCP progress notifications when the client asked for them.
const progressSink = (extra) => {
  const token = extra?._meta?.progressToken;
  if (token === undefined || !extra?.sendNotification) return undefined;
  let n = 0;
  return (message) =>
    extra
      .sendNotification({ method: "notifications/progress", params: { progressToken: token, progress: ++n, message } })
      .catch(() => {});
};
const tool = (method, build = (a) => a, opts = {}) => async (args, extra) => {
  try {
    return asText(await callApp(method, build(args), { ...opts, onProgress: progressSink(extra) }));
  } catch (e) {
    return asError(e);
  }
};

// ---- files ------------------------------------------------------------------
const IMPORT_EXT = { model: /\.(stl|3mf|step|stp|smg|filasim)$/i, loadCase: /\.sdz$/i };

async function readImport(file, kind) {
  const abs = path.resolve(String(file));
  if (!IMPORT_EXT[kind].test(abs))
    throw new Error(kind === "model" ? "Model must be .stl, .3mf, .step, .stp or a .smg / .filasim project." : "Load case must be a Fusion .sdz file.");
  if (IMPORT_DIRS.length && !IMPORT_DIRS.some((d) => abs === d || abs.startsWith(d + path.sep)))
    throw new Error(`Import is restricted to: ${IMPORT_DIRS.join(", ")} (SMG_IMPORT_DIRS).`);
  const st = await fs.stat(abs).catch(() => null);
  if (!st || !st.isFile()) throw new Error(`File not found: ${abs}`);
  if (st.size > MAX_IMPORT_BYTES) throw new Error(`File is larger than ${MAX_IMPORT_BYTES / 1048576} MB.`);
  return { name: path.basename(abs), dataBase64: (await fs.readFile(abs)).toString("base64") };
}

const safeName = (n) => String(n).replace(/[^A-Za-z0-9._-]+/g, "_").replace(/^\.+/, "_").slice(0, 120) || "export";

async function saveExport(result, filename) {
  await fs.mkdir(EXPORT_DIR, { recursive: true });
  const ext = path.extname(result.name);
  const name = filename ? safeName(filename.endsWith(ext) ? filename : filename + ext) : safeName(result.name);
  const target = path.join(EXPORT_DIR, name);
  await fs.writeFile(target, Buffer.from(result.dataBase64, "base64"));
  return { path: target, sizeBytes: result.sizeBytes };
}

// ---- face selection for pipelines (ids are only known after import) ----------
const faceSelect = z
  .object({
    type: z.string().optional(),
    minAreaMm2: z.number().nonnegative().optional(),
    normalNear: z.object({ direction: vec3, toleranceDeg: z.number().min(0).max(90).optional() }).optional(),
    near: z.object({ point: vec3, radiusMm: z.number().positive() }).optional(),
    pick: z.enum(["largest", "all"]).optional().describe('"largest" (default) takes the biggest matching face, "all" every match'),
  })
  .describe("Pick faces by geometry instead of by id (resolved after the model is imported)");

const loadSpec = z.object({
  kind: z.enum(["fixed", "frictionless", "displacement", "cylindrical", "elastic", "force", "pressure", "bearing", "moment", "accel", "mass"]),
  faces: z.array(z.number().int().nonnegative()).optional(),
  select: faceSelect.optional(),
  name: z.string().max(80).optional(),
  axes: z.tuple([z.boolean(), z.boolean(), z.boolean()]).optional(),
  disp: vec3.optional(),
  force: vec3.optional(),
  direction: z.union([vec3, z.enum(["into_surface", "out_of_surface"])]).optional(),
  magnitudeN: z.number().positive().optional(),
  pressureMpa: z.number().optional(),
  momentNmm: vec3.optional(),
  stiffnessNPerMm3: z.number().positive().optional().describe("elastic: bedding modulus k, N/mm³"),
  cylHeld: z.tuple([z.boolean(), z.boolean(), z.boolean()]).optional().describe("cylindrical: held [radial, tangential, axial]"),
  accelG: vec3.optional().describe("accel: acceleration vector in g"),
  magnitudeG: z.number().positive().optional().describe("accel: with `direction`"),
  massGrams: z.number().nonnegative().optional().describe("mass: grams"),
  pointMm: vec3.optional().describe("mass: centre of gravity, mm (default centroid of the faces)"),
  behavior: z.enum(["deformable", "rigid"]).optional(),
  // Aliases used by FusionGuard's fg-loads/1 conversion (normalised by normalizeLoadSpec)
  kN_mm3: z.number().positive().optional().describe("alias of stiffnessNPerMm3"),
  pressureMPa: z.number().optional().describe("alias of pressureMpa"),
  moment: vec3.optional().describe("alias of momentNmm"),
});

/** Map FusionGuard's field names onto the app's names. */
export function normalizeLoadSpec(spec) {
  const { kN_mm3, pressureMPa, moment, ...rest } = spec;
  if (kN_mm3 !== undefined && rest.stiffnessNPerMm3 === undefined) rest.stiffnessNPerMm3 = kN_mm3;
  if (pressureMPa !== undefined && rest.pressureMpa === undefined) rest.pressureMpa = pressureMPa;
  if (moment !== undefined && rest.momentNmm === undefined) rest.momentNmm = moment;
  return rest;
}

const materialSpec = z.object({
  name: z.string().min(1).max(60),
  process: z.enum(["fdm", "isotropic"]).optional().describe("fdm = printed (layered, anisotropic strength); isotropic = metal/resin (no build direction)"),
  e0: z.number().positive().optional().describe("Young's modulus, MPa"),
  nu: z.number().min(0).max(0.499).optional(),
  density: z.number().positive().optional().describe("g/cm³"),
  strength: z.number().positive().optional().describe("fdm: tensile strength in the layer plane, MPa"),
  strengthZ: z.number().positive().optional().describe("fdm: layer-adhesion strength (tension across layers), MPa"),
  shearStrengthZ: z.number().positive().optional(),
  yieldStrength: z.number().positive().optional().describe("MPa (isotropic: the failure limit)"),
  ultimateStrength: z.number().positive().optional(),
  tangentModulus: z.number().nonnegative().optional(),
  strainAtRupture: z.number().nonnegative().optional(),
  cte: z.number().nonnegative().optional().describe("1/°C"),
});

const printSettings = z.object({
  layerHeightMm: z.number().min(0.04).max(0.6).optional(),
  perimeters: z.number().int().min(1).max(8).optional(),
  lineWidthMm: z.number().min(0.1).max(1.5).optional(),
  topBottomLayers: z.number().int().min(0).max(20).optional(),
  printInfillPct: z.number().min(5).max(100).optional(),
  resolution: z.enum(["preview", "normal", "fine", "custom"]).optional(),
  cellSizeMm: z.number().min(0.05).max(20).optional().describe("Voxel size; switches resolution to custom"),
  snapVoxel: z.boolean().optional(),
  compositeSkin: z.boolean().optional(),
  anisotropicInfill: z.boolean().optional(),
});

const mmSettings = z.object({
  materials: z.array(z.string()).optional().describe("Library materials mixed with the part material; [] = single material"),
  maxPercent: z.record(z.string(), z.number().min(0).max(100).nullable()).optional().describe("Upper bound of a material's volume share in %, null removes it"),
  keepMaterial: z.string().optional().describe("Material kept at supports/load faces and in the printed skin"),
  weightCompliance: z.number().min(0).optional(),
  weightRisk: z.number().min(0).optional(),
  riskExponent: z.number().min(1).max(64).optional(),
  cells: z.number().int().min(200).max(200000).optional().describe("Solid cells of the multi-material grid (default 3000)"),
  maxIterations: z.number().int().min(1).max(2000).optional(),
  filterRadiusMm: z.number().min(0).max(50).optional(),
  multiStart: z.boolean().optional(),
  printedSkin: z.boolean().optional(),
  layerAdhesion: z.boolean().optional(),
  bondPercent: z.number().min(0).max(100).optional().describe("Bond between different materials, % of the weaker layer strength"),
});

async function resolveFaces(spec) {
  if (spec.kind === "accel") return [];
  if (spec.faces?.length) return spec.faces;
  if (!spec.select) throw new Error("A load needs `faces` or `select`.");
  const { pick, ...q } = spec.select;
  const r = await callApp("list_faces", { ...q, limit: 500 });
  if (!r.faces.length) throw new Error(`No face matches the selection ${JSON.stringify(spec.select)} — loosen it or check list_faces.`);
  return pick === "all" ? r.faces.map((f) => f.id) : [r.faces[0].id];
}

export function buildServer() {
  const server = new McpServer({ name: "smartmaterialgenerator", version: "0.1.0" });

  server.registerTool(
    "get_model",
    {
      description:
        "Describe the model loaded in smartMaterialGenerator: bounding box, size, units (mm, N, MPa, N·mm), triangle count, number of loads already set. Z is the build direction. Call this first.",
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
    "add_cylindrical_support",
    {
      description:
        "Support on a bore/pin surface (must be a cylindrical face, e.g. a screw hole). cylHeld = which local directions are held [radial, tangential, axial]; default [true,false,true] = journal bearing (carries radial load, holds axially, may turn). Rejected if the faces are not a cylinder.",
      inputSchema: { faces, cylHeld: z.tuple([z.boolean(), z.boolean(), z.boolean()]).optional(), name },
    },
    tool("add_load", (a) => ({ ...a, kind: "cylindrical" }))
  );

  server.registerTool(
    "add_elastic_support",
    {
      description:
        "Spring-like (elastic foundation) support: every point of the faces gets a spring proportional to its area, stiffness = bedding modulus k in N/mm³ (σ = k·u). Typical: ~100 printed-plastic mount, 1-10 rubber/gasket, >=5000 behaves like fixed.",
      inputSchema: { faces, stiffnessNPerMm3: z.number().positive(), name },
    },
    tool("add_load", (a) => ({ ...a, kind: "elastic" }))
  );

  server.registerTool(
    "add_bearing_load",
    {
      description:
        "Bearing (pin) load on a bore face: force pressed into the cylindrical surface with a cosine distribution on the loaded half. Give `force` [Fx,Fy,Fz] N, or `direction` vector plus `magnitudeN` (the way the pin presses). Faces must be a cylinder.",
      inputSchema: {
        faces,
        force: vec3.optional(),
        direction: vec3.optional(),
        magnitudeN: z.number().positive().optional(),
        name,
      },
    },
    tool("add_load", (a) => ({ ...a, kind: "bearing" }))
  );

  server.registerTool(
    "add_acceleration",
    {
      description:
        "Whole-body acceleration (gravity, shock): loads self-weight and every point mass with F = m·a. Give accelG [ax,ay,az] in g (gravity is [0,0,-1]) or `direction` plus `magnitudeG`. No faces needed.",
      inputSchema: { accelG: vec3.optional(), direction: vec3.optional(), magnitudeG: z.number().positive().optional(), name },
    },
    tool("add_load", (a) => ({ ...a, kind: "accel", faces: [] }))
  );

  server.registerTool(
    "add_point_mass",
    {
      description:
        "Remote point mass (a motor, a battery …) of `massGrams` with its centre of gravity at `pointMm` (default: centroid of the faces), bolted to the faces. It loads the part only together with an acceleration (add_acceleration). behavior deformable (load only, default) or rigid.",
      inputSchema: { faces, massGrams: z.number().nonnegative(), pointMm: vec3.optional(), behavior: z.enum(["deformable", "rigid"]).optional(), name },
    },
    tool("add_load", (a) => ({ ...a, kind: "mass" }))
  );

  // ---- materials, print settings, multi-material ------------------------------
  server.registerTool(
    "list_materials",
    {
      description:
        "Material library (E, ν, density, strengths; values are placeholders unless the user entered measured data), the current part material and the multi-material mix settings.",
      inputSchema: {},
    },
    tool("list_materials")
  );

  server.registerTool(
    "set_part_material",
    { description: "Choose the part material (the first material of any mix) from the library by name.", inputSchema: { name: z.string() } },
    tool("set_part_material")
  );

  server.registerTool(
    "upsert_material",
    {
      description:
        "Add a library material or change the one with this name (omitted fields keep their value). Use measured values; units MPa, g/cm³. process fdm needs strength and strengthZ (layer adhesion); isotropic needs yieldStrength.",
      inputSchema: materialSpec.shape,
    },
    tool("upsert_material")
  );

  server.registerTool(
    "remove_material",
    { description: "Remove a library material (not the current part material).", inputSchema: { name: z.string() } },
    tool("remove_material")
  );

  server.registerTool(
    "get_print_settings",
    { description: "Print settings: layer height, perimeters, line width, top/bottom layers, infill %, resolution / voxel size.", inputSchema: {} },
    tool("print_settings", () => ({}))
  );

  server.registerTool(
    "set_print_settings",
    {
      description:
        "Change print settings (only the given fields). layerHeightMm scales the top/bottom shell thickness and the layer-adhesion model; it does not change the voxel grid. cellSizeMm / resolution set the FEM voxel size (smaller = slower, more exact). Invalidates results that depend on them.",
      inputSchema: printSettings.shape,
    },
    tool("print_settings", (a) => {
      if (!Object.keys(a).length) throw new Error("Give at least one setting.");
      return a;
    })
  );

  server.registerTool(
    "get_multi_material",
    { description: "Current multi-material setup: part material, mix, keep material, volume limits, weights, grid cells.", inputSchema: {} },
    tool("multi_material", () => ({}))
  );

  server.registerTool(
    "set_multi_material",
    {
      description:
        "Configure a multi-material design: `materials` = extra library materials mixed with the part material (the part material is always in the mix; [] returns to a single material). Optional volume caps, keep material, objective weights (stiffness vs cracking risk), grid size, bond between materials. Then call run_multi_material.",
      inputSchema: mmSettings.shape,
    },
    tool("multi_material", (a) => {
      if (!Object.keys(a).length) throw new Error("Give at least one setting (see get_multi_material).");
      return a;
    })
  );

  server.registerTool(
    "run_multi_material",
    {
      description:
        "Optimize where each material of the mix goes (stiffness vs cracking risk, incl. layer adhesion and bond between materials) for the current loads. Needs supports + loads and at least one extra material. Returns volume share per material, compliance, max displacement, failure risk and the single-material baselines. Takes minutes on large parts; progress is reported.",
      inputSchema: {},
    },
    tool("run_multi_material", (a) => a, { silenceMs: SILENCE_MS })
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

  server.registerTool(
    "get_viewport",
    {
      description:
        'See the 3D viewport as an annotated image plus numbers. Returns a picture (loads/supports as numbered discs, force arrows, optional face ids, axes triad, scale bar, colour legend for results) and a JSON text with the pixel-to-mm scale, camera axes, a marker table (number -> load id, faces, values) and a reading guide. view: "iso" (default), front/back/left/right/top/bottom, "current" (the user\'s camera) or "sheet" (iso + front + top + right in one image — cheapest way to understand the part). Use faceLabels to read face ids off the picture before add_support/add_force. mode "result" or field (e.g. "u" displacement, "vm" von Mises, "sf" safety factor) shows a result after run_analysis/run_optimization. Note: mode/field switch the app\'s view; the camera is restored.',
      inputSchema: {
        view: z.enum(["iso", "front", "back", "left", "right", "top", "bottom", "current", "sheet"]).optional(),
        mode: z.enum(["setup", "result"]).optional(),
        field: z.string().max(12).optional().describe('Result field id, e.g. "u", "vm", "sf", "s1", "reaction"'),
        loads: z.boolean().optional().describe("Draw numbered load/support markers (default true)"),
        faceLabels: z.boolean().optional().describe("Draw face ids on front-facing faces (default false)"),
        minFaceAreaMm2: z.number().nonnegative().optional().describe("Skip small faces when labelling"),
        maxDim: z.number().int().min(300).max(2000).optional().describe("Longest image side in px (default 900, sheet 1400)"),
        format: z.enum(["jpeg", "png"]).optional().describe("Default jpeg (smaller)"),
      },
    },
    async (args, extra) => {
      try {
        const r = await callApp("get_viewport", args, { silenceMs: TIMEOUT_MS * 2, onProgress: progressSink(extra) });
        const { image, ...rest } = r;
        return {
          content: [
            { type: "image", data: image.dataBase64, mimeType: image.mime },
            { type: "text", text: JSON.stringify({ image: { width: image.width, height: image.height, mime: image.mime }, ...rest }, null, 2) },
          ],
        };
      } catch (e) {
        return asError(e);
      }
    }
  );

  // ---- pipeline tools -------------------------------------------------------
  const LONG = { silenceMs: SILENCE_MS };

  server.registerTool(
    "import_model",
    {
      description:
        "Load a model into smartMaterialGenerator from a file on this computer (.stl, .3mf, .step/.stp, or a saved .smg / .filasim project). Replaces the current model and its loads. STEP is needed for Fusion load cases. Returns the model summary.",
      inputSchema: { path: z.string().describe("Absolute path of the file") },
    },
    async ({ path: file }, extra) => {
      try {
        const f = await readImport(file, "model");
        return asText(await callApp("import_files", { files: [f] }, { ...LONG, onProgress: progressSink(extra) }));
      } catch (e) {
        return asError(e);
      }
    }
  );

  server.registerTool(
    "import_load_case",
    {
      description:
        "Apply a Fusion simulation setup (.sdz) to the loaded STEP model: supports, forces, moments and material. The matching STEP of the same body must already be imported. Replaces existing loads. Returns what was applied and what was not.",
      inputSchema: { path: z.string().describe("Absolute path of the .sdz file") },
    },
    async ({ path: file }, extra) => {
      try {
        const f = await readImport(file, "loadCase");
        return asText(await callApp("import_files", { files: [f] }, { ...LONG, onProgress: progressSink(extra) }));
      } catch (e) {
        return asError(e);
      }
    }
  );

  server.registerTool(
    "run_analysis",
    {
      description:
        "Verify the current setup with a static analysis (Analyze step): solves the model under all supports and loads and returns stiffness values: per load stiffness (N/mm), displacements, compliance, support reactions and the force balance. asPrinted=true models the print (walls + infill); false uses solid material.",
      inputSchema: {
        asPrinted: z.boolean().optional().describe("Default: the app's current setting"),
        infillPct: z.number().min(1).max(100).optional().describe("Uniform infill for an as-printed analysis"),
      },
    },
    tool("run_analysis", (a) => a, LONG)
  );

  server.registerTool(
    "run_optimization",
    {
      description:
        "Optimize the infill (graded/binary) or the shape (solid) for the current loads and verify the result. Can take minutes to hours on large parts; progress is reported. Returns mass, infill levels, stiffness compared with solid and uniform infill, and the stiffness values per load of the optimized design.",
      inputSchema: {
        budgetPct: z.number().min(1).max(100).optional().describe("Target mean infill (or retained volume) in percent"),
        mode: z.enum(["graded", "binary", "solid"]).optional(),
      },
    },
    tool("run_optimization", (a) => a, LONG)
  );

  server.registerTool(
    "get_stiffness",
    {
      description: "Stiffness report of the solution currently in the app (last analysis or optimization) without solving again.",
      inputSchema: {},
    },
    tool("get_results")
  );

  server.registerTool(
    "export",
    {
      description:
        'Export a file into the export folder and return its path. "project" = smartMaterialGenerator project with model, ALL loads/supports, load steps and settings; "project_with_results" adds the FEA results; "slicer_3mf" = optimized infill regions for OrcaSlicer/Bambu/Prusa (needs an optimization); "shape_stl" = optimized shape (Part Topo); "modifiers_zip" = region STLs.',
      inputSchema: {
        kind: z.enum(["project", "project_with_results", "slicer_3mf", "shape_stl", "modifiers_zip"]),
        filename: z.string().max(100).optional().describe("File name without folders; default: the app's name"),
      },
    },
    async ({ kind, filename }, extra) => {
      try {
        const r = await callApp("export", { kind }, { ...LONG, onProgress: progressSink(extra) });
        const saved = await saveExport(r, filename);
        return asText({ kind, ...saved, exportDir: EXPORT_DIR });
      } catch (e) {
        return asError(e);
      }
    }
  );

  server.registerTool(
    "run_pipeline",
    {
      description:
        "The whole pipeline in one call: import model (and optional Fusion load case) -> set supports and loads -> verify with a static analysis -> optionally optimize -> export. Each step is optional; the first failing step stops the run and the partial results are returned. Loads can pick faces by geometry (`select`) because face ids are unknown before import. Writes the files plus a JSON report (all loads, stiffness values) into the export folder.",
      inputSchema: {
        modelPath: z.string().optional().describe("Model file; omit to use the model already open in the app"),
        loadCasePath: z.string().optional().describe("Fusion .sdz to apply after the model"),
        clearLoads: z.boolean().optional().describe("Remove existing loads before adding `loads`"),
        loads: z.array(loadSpec).optional(),
        materials: z.array(materialSpec).optional().describe("Library materials to add/change before anything else"),
        partMaterial: z.string().optional().describe("Part material (library name)"),
        printSettings: printSettings.optional().describe("Layer height, walls, infill, voxel size"),
        multiMaterial: z
          .object({ settings: mmSettings.optional(), run: z.boolean().optional().describe("Run the multi-material optimization after the analysis") })
          .optional(),
        analysis: z
          .object({ asPrinted: z.boolean().optional(), infillPct: z.number().min(1).max(100).optional() })
          .or(z.literal(false))
          .optional()
          .describe("Default: run the analysis. false skips it."),
        optimize: z
          .object({ budgetPct: z.number().min(1).max(100).optional(), mode: z.enum(["graded", "binary", "solid"]).optional() })
          .optional()
          .describe("Give to run the optimization"),
        exports: z
          .array(z.enum(["project", "project_with_results", "slicer_3mf", "shape_stl", "modifiers_zip"]))
          .optional()
          .describe('Default ["project"] (model + all loads); add "slicer_3mf" after an optimization'),
        name: z.string().max(80).optional().describe("Base name for the exported files and the report"),
      },
    },
    async (a, extra) => {
      const onProgress = progressSink(extra);
      const out = { steps: [], files: [] };
      const step = async (label, fn) => {
        onProgress?.(label);
        try {
          const r = await fn();
          out.steps.push({ step: label, ok: true });
          return r;
        } catch (e) {
          out.steps.push({ step: label, ok: false, error: e instanceof Error ? e.message : String(e) });
          throw e;
        }
      };
      try {
        if (a.modelPath) {
          const f = await readImport(a.modelPath, "model");
          out.model = await step("import model", () => callApp("import_files", { files: [f] }, { ...LONG, onProgress }));
        }
        if (a.loadCasePath) {
          const f = await readImport(a.loadCasePath, "loadCase");
          out.loadCase = await step("import load case", () => callApp("import_files", { files: [f] }, { ...LONG, onProgress }));
        }
        out.model = (await callApp("get_model")) ?? out.model;
        for (const m of a.materials ?? []) await step(`material ${m.name}`, () => callApp("upsert_material", m));
        if (a.partMaterial) await step("part material", () => callApp("set_part_material", { name: a.partMaterial }));
        if (a.printSettings && Object.keys(a.printSettings).length)
          out.printSettings = await step("print settings", () => callApp("print_settings", a.printSettings));
        if (a.multiMaterial?.settings && Object.keys(a.multiMaterial.settings).length)
          out.multiMaterialSetup = await step("multi-material settings", () => callApp("multi_material", a.multiMaterial.settings));
        if (a.clearLoads) await step("clear loads", () => callApp("clear_loads"));
        const placed = [];
        for (const [i, rawSpec] of (a.loads ?? []).entries()) {
          const spec = normalizeLoadSpec(rawSpec);
          const { select, ...rest } = spec;
          placed.push(
            await step(`load ${i + 1} (${spec.kind})`, async () => {
              const faces = await resolveFaces(spec);
              return callApp("add_load", { ...rest, faces });
            })
          );
        }
        out.loadsPlaced = placed;
        out.setup = await callApp("check_setup");
        if (a.analysis !== false) {
          out.analysis = await step("analysis", () => callApp("run_analysis", a.analysis ?? {}, { ...LONG, onProgress }));
        }
        if (a.optimize) {
          out.optimization = await step("optimization", () => callApp("run_optimization", a.optimize, { ...LONG, onProgress }));
        }
        if (a.multiMaterial?.run) {
          out.multiMaterial = await step("multi-material optimization", () => callApp("run_multi_material", {}, { ...LONG, onProgress }));
        }
        out.loads = await callApp("list_loads");
        out.materials = await callApp("list_materials");
        out.printSettings = await callApp("print_settings", {});
        const base = safeName(a.name ?? path.parse(a.modelPath ?? "part").name);
        for (const kind of a.exports ?? ["project"]) {
          const r = await step(`export ${kind}`, () => callApp("export", { kind }, { ...LONG, onProgress }));
          const saved = await saveExport(r, `${base}_${kind}${path.extname(r.name)}`);
          out.files.push({ kind, ...saved });
        }
        out.ok = true;
      } catch (e) {
        out.ok = false;
        out.error = e instanceof Error ? e.message : String(e);
      }
      // Report next to the exports: every load plus the stiffness values.
      try {
        await fs.mkdir(EXPORT_DIR, { recursive: true });
        const reportPath = path.join(EXPORT_DIR, `${safeName(a.name ?? path.parse(a.modelPath ?? "part").name)}_report.json`);
        await fs.writeFile(reportPath, JSON.stringify(out, null, 2));
        out.reportPath = reportPath;
      } catch {
        /* the result itself is still returned */
      }
      return out.ok ? asText(out) : { isError: true, content: [{ type: "text", text: JSON.stringify(out, null, 2) }] };
    }
  );

  server.registerTool(
    "optimize_shape_native",
    {
      description:
        "Smooth shape optimization on the native multi-core engine (no browser, no 4 GB limit; use for 100k-1M voxels). Give a job (model, material, bcs with face `select`, optimize, export) as an object or a job file path. Writes shape_fine.stl and shape.step (closed solid, tolerance-decimated) plus summary.json into the output folder and returns the summary and file list. Runs minutes to hours; progress lines are reported. Job format: see crates/filasim-native/README.md. Needs the binary (env SMG_NATIVE or target/release/filasim-native).",
      inputSchema: {
        job: z.record(z.string(), z.any()).optional().describe("Job object (as in the README); `model` must be a path"),
        jobPath: z.string().optional().describe("Existing job.json instead of `job`"),
        name: z.string().max(80).optional(),
        outDir: z.string().optional().describe("Output folder (default: export folder / <name>)"),
        threads: z.number().int().min(1).max(256).optional().describe("CPU threads (default: all)"),
      },
    },
    async (a, extra) => {
      const onProgress = progressSink(extra);
      try {
        const bin = env("NATIVE") ?? path.resolve(path.dirname(new URL(import.meta.url).pathname), "../target/release/filasim-native");
        await fs.access(bin).catch(() => {
          throw new Error(`filasim-native not found at ${bin}. Build: cargo build --release -p filasim-native, or set SMG_NATIVE.`);
        });
        if (!a.job && !a.jobPath) throw new Error("Give `job` or `jobPath`.");
        const name = safeName(a.name ?? "shape");
        const out = path.resolve(a.outDir ?? path.join(EXPORT_DIR, name));
        await fs.mkdir(out, { recursive: true });
        let jobPath = a.jobPath;
        if (!jobPath) {
          jobPath = path.join(out, "job.json");
          const job = { ...a.job };
          if (typeof job.model === "string") job.model = path.resolve(job.model);
          await fs.writeFile(jobPath, JSON.stringify(job, null, 2));
        }
        const env = { ...process.env, ...(a.threads ? { RAYON_NUM_THREADS: String(a.threads) } : {}) };
        const code = await new Promise((resolve, reject) => {
          const p = spawn(bin, ["run", jobPath, "--out", out], { env, stdio: ["ignore", "pipe", "pipe"] });
          let tail = "";
          const feed = (b) => {
            for (const line of b.toString().split("\n")) {
              if (!line.trim()) continue;
              tail = (tail + "\n" + line).slice(-4000);
              onProgress?.(line.slice(0, 200));
            }
          };
          p.stdout.on("data", feed);
          p.stderr.on("data", feed);
          p.on("error", reject);
          p.on("close", (c) => (c === 0 ? resolve(0) : reject(new Error(`filasim-native exited with ${c}:\n${tail}`))));
        });
        const summary = JSON.parse(await fs.readFile(path.join(out, "summary.json"), "utf8"));
        const files = (await fs.readdir(out)).map((f) => path.join(out, f));
        return asText({ ok: code === 0, outDir: out, files, summary });
      } catch (e) {
        return { isError: true, content: [{ type: "text", text: e instanceof Error ? e.message : String(e) }] };
      }
    }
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
