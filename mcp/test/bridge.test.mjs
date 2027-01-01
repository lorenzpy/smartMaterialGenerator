// SPDX-License-Identifier: AGPL-3.0-only
// End-to-end test of the MCP server with a fake app: real MCP client over stdio,
// real WebSocket to the bridge. Run: node test/bridge.test.mjs
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import WebSocket from "ws";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { mkdtempSync, writeFileSync, readFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const work = mkdtempSync(path.join(tmpdir(), "filasim-mcp-test-"));
const exportDir = path.join(work, "out");
writeFileSync(path.join(work, "part.stl"), "solid x\nendsolid x\n");
writeFileSync(path.join(work, "case.sdz"), "PK");
writeFileSync(path.join(work, "notes.txt"), "no");

const PORT = 20000 + Math.floor(Math.random() * 20000);
const transport = new StdioClientTransport({
  command: process.execPath,
  args: [fileURLToPath(new URL("../server.mjs", import.meta.url))],
  env: { ...process.env, SMG_PORT: String(PORT), SMG_TIMEOUT_MS: "2000", SMG_SILENCE_MS: "1500", SMG_EXPORT_DIR: exportDir },
  stderr: "pipe",
});
transport.stderr?.on("data", (d) => process.stderr.write("[srv] " + d));
const client = new Client({ name: "test", version: "0" });
process.on("exit", () => { try { transport.close(); } catch {} });
process.on("uncaughtException", (e) => { console.error(e); process.exit(1); });
await client.connect(transport);

const text = (r) => r.content[0].text;
const tools = (await client.listTools()).tools.map((t) => t.name).sort();
assert.deepEqual(tools, [
  "add_acceleration", "add_bearing_load", "add_cylindrical_support", "add_elastic_support", "add_force", "add_moment", "add_point_mass", "add_pressure", "add_support",
  "check_setup", "clear_loads", "export", "get_model", "get_multi_material", "get_print_settings", "get_stiffness", "get_viewport", "import_load_case", "import_model",
  "list_faces", "list_loads", "list_materials", "optimize_shape_native", "remove_load", "remove_material", "run_analysis", "run_multi_material", "run_optimization", "run_pipeline",
  "set_multi_material", "set_part_material", "set_print_settings", "upsert_material",
]);

// 1) no app connected -> clear, actionable error
let r = await client.callTool({ name: "get_model", arguments: {} });
assert.equal(r.isError, true);
assert.match(text(r), /not connected/);

// 2) fake app
const calls = [];
const ws = new WebSocket(`ws://127.0.0.1:${PORT}`);
await new Promise((res, rej) => { ws.on("open", res); ws.on("error", rej); });
ws.send(JSON.stringify({ hello: "smartmaterialgenerator" }));
ws.on("message", (raw) => {
  const m = JSON.parse(String(raw));
  calls.push(m);
  if (m.method === "add_load" && m.params.kind === "force" && m.params.magnitudeN === 999)
    return ws.send(JSON.stringify({ id: m.id, error: "Unknown face id(s): 77 (see list_faces)." }));
  if (m.method === "check_setup" && calls.some((c) => c.method === "__silent")) return;
  if (m.method === "check_setup" && globalThis.__silentCheck) return; // never answers -> timeout path
  if (m.method === "import_files") return ws.send(JSON.stringify({ id: m.id, result: { files: m.params.files.map((f) => [f.name, Buffer.from(f.dataBase64, "base64").length]) } }));
  if (m.method === "list_faces") return ws.send(JSON.stringify({ id: m.id, result: { total: 2, faces: [{ id: 11, areaMm2: 90 }, { id: 4, areaMm2: 40 }] } }));
  if (m.method === "run_analysis") { // long call: progress first, then result
    ws.send(JSON.stringify({ id: m.id, progress: "Solving — iteration 5…" }));
    return setTimeout(() => ws.send(JSON.stringify({ id: m.id, result: { kind: "analysis", loads: [{ name: "Top", stiffness: 1234.5, stiffnessUnit: "N/mm" }] } })), 300);
  }
  if (m.method === "get_viewport")
    return ws.send(JSON.stringify({ id: m.id, result: { image: { dataBase64: Buffer.from("IMG").toString("base64"), mime: "image/jpeg", width: 900, height: 600 }, markers: [{ n: 1, id: "bc3" }], views: [{ name: "iso", mmPerPixel: 0.08 }], readingGuide: "x" } }));
  if (m.method === "export") return ws.send(JSON.stringify({ id: m.id, result: { name: `part_${m.params.kind}.filasim`, mime: "x", sizeBytes: 5, dataBase64: Buffer.from("hello").toString("base64") } }));
  ws.send(JSON.stringify({ id: m.id, result: { echo: m.method, params: m.params } }));
});
await new Promise((r) => setTimeout(r, 200));

r = await client.callTool({ name: "get_model", arguments: {} });
assert.equal(JSON.parse(text(r)).echo, "get_model");

r = await client.callTool({ name: "add_support", arguments: { faces: [3], kind: "fixed" } });
assert.deepEqual(JSON.parse(text(r)).params, { faces: [3], kind: "fixed" });

r = await client.callTool({ name: "add_force", arguments: { faces: [5], direction: "into_surface", magnitudeN: 50 } });
assert.deepEqual(JSON.parse(text(r)).params, { faces: [5], direction: "into_surface", magnitudeN: 50, kind: "force" });

r = await client.callTool({ name: "add_pressure", arguments: { faces: [5], pressureMpa: 0.2 } });
assert.equal(JSON.parse(text(r)).params.kind, "pressure");

r = await client.callTool({ name: "add_moment", arguments: { faces: [5], momentNmm: [0, 0, 1000] } });
assert.equal(JSON.parse(text(r)).params.kind, "moment");

// 2b) the other load kinds, materials, print settings, multi-material
const P = async (name, args) => JSON.parse(text(await client.callTool({ name, arguments: args })));
let q = await P("add_cylindrical_support", { faces: [8], cylHeld: [true, true, false] });
assert.equal(q.params.kind, "cylindrical"); assert.deepEqual(q.params.cylHeld, [true, true, false]);
q = await P("add_elastic_support", { faces: [2], stiffnessNPerMm3: 120 });
assert.equal(q.params.kind, "elastic"); assert.equal(q.params.stiffnessNPerMm3, 120);
q = await P("add_bearing_load", { faces: [8], direction: [0, -1, 0], magnitudeN: 40 });
assert.equal(q.params.kind, "bearing");
q = await P("add_acceleration", { accelG: [0, 0, -1] });
assert.equal(q.params.kind, "accel"); assert.deepEqual(q.params.faces, []);
q = await P("add_point_mass", { faces: [9], massGrams: 150, pointMm: [1, 2, 3] });
assert.equal(q.params.kind, "mass"); assert.equal(q.params.massGrams, 150);
q = await P("upsert_material", { name: "PA-CF", e0: 5000, strength: 70, strengthZ: 30, density: 1.2 });
assert.equal(q.echo, "upsert_material"); assert.equal(q.params.e0, 5000);
q = await P("set_part_material", { name: "PETG" }); assert.equal(q.params.name, "PETG");
q = await P("set_print_settings", { layerHeightMm: 0.12, cellSizeMm: 0.8 });
assert.equal(q.echo, "print_settings"); assert.equal(q.params.layerHeightMm, 0.12);
q = await P("get_print_settings", {}); assert.deepEqual(q.params, {});
q = await P("set_multi_material", { materials: ["TPU 95A (Testwert)"], maxPercent: { "TPU 95A (Testwert)": 30 }, bondPercent: 50 });
assert.equal(q.echo, "multi_material"); assert.equal(q.params.bondPercent, 50);
q = await P("get_multi_material", {}); assert.deepEqual(q.params, {});
q = await P("run_multi_material", {}); assert.equal(q.echo, "run_multi_material");
r = await client.callTool({ name: "set_print_settings", arguments: { layerHeightMm: 5 } }).catch((e) => ({ isError: true, content: [{ text: String(e) }] }));
assert.equal(r.isError, true);
r = await client.callTool({ name: "set_print_settings", arguments: {} });
assert.equal(r.isError, true);
// pipeline passes materials / print / multi-material in order
{
  const n0 = calls.length;
  await client.callTool({ name: "run_pipeline", arguments: {
    materials: [{ name: "Soft", e0: 100 }], partMaterial: "PETG", printSettings: { layerHeightMm: 0.16 },
    multiMaterial: { settings: { materials: ["Soft"] }, run: true },
    loads: [{ kind: "accel", accelG: [0, 0, -1] }], analysis: false, exports: [],
  } });
  const seq = calls.slice(n0).map((c) => c.method);
  const idx = (m) => seq.indexOf(m);
  assert.ok(idx("upsert_material") < idx("set_part_material") && idx("set_part_material") < idx("print_settings") && idx("print_settings") < idx("multi_material") && idx("multi_material") < idx("add_load"), seq.join(","));
  assert.ok(seq.includes("run_multi_material"));
  assert.deepEqual(calls.slice(n0).find((c) => c.method === "add_load").params.faces, [], "accel needs no faces");
}

// 3) schema validation happens before anything reaches the app
const before = calls.length;
r = await client.callTool({ name: "add_force", arguments: { faces: [], magnitudeN: 5 } }).catch((e) => ({ isError: true, content: [{ text: String(e) }] }));
assert.equal(r.isError, true);
r = await client.callTool({ name: "add_pressure", arguments: { faces: [1], pressureMpa: 0 } }).catch((e) => ({ isError: true, content: [{ text: String(e) }] }));
assert.equal(r.isError, true);
assert.equal(calls.length, before, "invalid input must not reach the app");

// 4) app-side error is passed on
r = await client.callTool({ name: "add_force", arguments: { faces: [77], direction: [0, 0, -1], magnitudeN: 999 } });
assert.equal(r.isError, true);
assert.match(text(r), /Unknown face id/);

// 5) timeout
globalThis.__silentCheck = true;
r = await client.callTool({ name: "check_setup", arguments: {} });
assert.equal(r.isError, true);
assert.match(text(r), /did not answer/);

globalThis.__silentCheck = false;

// 5b) import tools: type whitelist, then the file reaches the app as base64
r = await client.callTool({ name: "import_model", arguments: { path: path.join(work, "notes.txt") } });
assert.equal(r.isError, true);
assert.match(text(r), /Model must be/);
r = await client.callTool({ name: "import_model", arguments: { path: path.join(work, "nope.stl") } });
assert.match(text(r), /File not found/);
r = await client.callTool({ name: "import_model", arguments: { path: path.join(work, "part.stl") } });
assert.deepEqual(JSON.parse(text(r)).files, [["part.stl", 19]]);
r = await client.callTool({ name: "import_load_case", arguments: { path: path.join(work, "part.stl") } });
assert.match(text(r), /Fusion \.sdz/);

// 5b2) viewport: an image block plus a JSON text block
r = await client.callTool({ name: "get_viewport", arguments: { view: "sheet", faceLabels: true } });
assert.equal(r.content[0].type, "image");
assert.equal(r.content[0].mimeType, "image/jpeg");
assert.equal(Buffer.from(r.content[0].data, "base64").toString(), "IMG");
assert.equal(JSON.parse(r.content[1].text).markers[0].id, "bc3");
assert.equal(calls.at(-1).params.view, "sheet");
r = await client.callTool({ name: "get_viewport", arguments: { view: "diagonal" } }).catch((e) => ({ isError: true, content: [{ text: String(e) }] }));
assert.equal(r.isError, true);

// 5c) export lands in the export folder, never outside it
r = await client.callTool({ name: "export", arguments: { kind: "project", filename: "../../evil" } });
const exported = JSON.parse(text(r));
assert.ok(exported.path.startsWith(exportDir + path.sep), exported.path);
assert.equal(readFileSync(exported.path, "utf8"), "hello");

// 5d) whole pipeline: import -> loads picked by geometry -> analysis (with progress) -> export -> report
const progress = [];
r = await client.callTool(
  {
    name: "run_pipeline",
    arguments: {
      modelPath: path.join(work, "part.stl"),
      loads: [
        { kind: "fixed", select: { normalNear: { direction: [0, 0, -1] } } },
        { kind: "force", select: { normalNear: { direction: [0, 0, 1] }, pick: "all" }, direction: "into_surface", magnitudeN: 40 },
      ],
      exports: ["project"],
      name: "demo",
    },
  },
  undefined,
  { onprogress: (p) => progress.push(p.message), timeout: 20000 }
);
const pipe = JSON.parse(text(r));
assert.equal(pipe.ok, true, text(r));
const addCalls = calls.filter((c) => c.method === "add_load");
assert.deepEqual(addCalls.at(-2).params.faces, [11], "largest matching face is picked by default");
assert.deepEqual(addCalls.at(-1).params.faces, [11, 4], 'pick "all" takes every match');
assert.equal(pipe.analysis.loads[0].stiffness, 1234.5);
assert.ok(progress.some((m) => /Solving/.test(m)), "progress from the app is forwarded: " + progress.join("|"));
assert.ok(existsSync(pipe.files[0].path));
assert.equal(JSON.parse(readFileSync(pipe.reportPath, "utf8")).analysis.loads[0].stiffness, 1234.5);

// pipeline stops at the failing step and still returns the partial result
r = await client.callTool({ name: "run_pipeline", arguments: { modelPath: path.join(work, "notes.txt") } });
assert.equal(r.isError, true);

// 6) browser origin from a foreign site is refused
const evil = new WebSocket(`ws://127.0.0.1:${PORT}`, { origin: "https://evil.example" });
const refused = await new Promise((res) => { evil.on("open", () => res(false)); evil.on("error", () => res(true)); evil.on("unexpected-response", () => res(true)); });
assert.equal(refused, true, "foreign origin must be rejected");

ws.close();
await client.close();
console.log("mcp bridge test: ok");

// FusionGuard field-name aliases
{
  const { normalizeLoadSpec } = await import("../server.mjs");
  const r = normalizeLoadSpec({ kind: "elastic", kN_mm3: 5, pressureMPa: 0.2, moment: [0, 0, 100] });
  assert.equal(r.stiffnessNPerMm3, 5);
  assert.equal(r.pressureMpa, 0.2);
  assert.deepEqual(r.momentNmm, [0, 0, 100]);
  assert.ok(!("kN_mm3" in r));
  console.log("ok: FusionGuard aliases");
}
